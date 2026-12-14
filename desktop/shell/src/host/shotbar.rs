//! The screenshot bar's side of the host (design 9.2.13): the bar panel,
//! area and screen pictures, and screen recording
//! ([`crate::services::recorder`]). Only the bar's own page reaches the
//! `Capture` calls.
//!
//! - The bar opens over the main screen and closes before any picture is
//!   taken (after [`HIDE_WAIT`], so the compositor has drawn without it).
//! - A picture is cropped in the shell and saved to `Pictures/Screenshots`
//!   like Print's; nothing is sent anywhere.
//! - Recording: one at a time, the main screen only, `~/Videos`. The bar
//!   closes when it starts (a full-screen bar would cover the screen);
//!   opening it again shows Stop. It stops on lock, when its screen goes,
//!   and after two hours, each with a notification.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gtk4::prelude::*;
use gtk4::{gdk, gio, glib};
use pikko_bridge::{Call, CaptureMode, Event, Surface};
use serde_json::{Value, json};

use super::Host;
use crate::services::recorder::{self, Finished, RecError};
use crate::surfaces::shotbar::WINDOW_NOT_READY;
use crate::wl::capture;
use pikko_shell_core::screenshot;

const ONLY_IN_SHOTBAR: &str = "That's done in the screenshot bar.";
const ALREADY_RECORDING: &str = "Already recording. Stop that recording first.";
const NO_SCREEN: &str = "Plutos can't find the screen to capture.";
const NO_RECORDER: &str = "Screen recording isn't installed on this computer.";
const NOT_RECORDED: &str = "Plutos couldn't start recording. Try again.";
/// The bar's view is freed soon after it closes (not inside the page's own
/// call, so its reply still has a page to reach).
const FREE_SOON: Duration = Duration::from_millis(50);
/// How long the compositor gets to draw the screen without the bar.
const HIDE_WAIT: Duration = Duration::from_millis(250);
/// How often a running recording is checked.
const WATCH_EVERY: u32 = 1;

/// A rectangle in the screen's logical pixels.
type Rect = (u32, u32, u32, u32);

/// Why a recording ends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    /// The user pressed Stop.
    User,
    /// The screen locked.
    Lock,
    /// The screen went away.
    ScreenGone,
    /// Two hours passed.
    TooLong,
}

fn videos_dir() -> PathBuf {
    glib::user_special_dir(glib::UserDirectory::Videos)
        .unwrap_or_else(|| glib::home_dir().join("Videos"))
}

impl Host {
    /// Shift+Print: the bar opens over the main screen, or closes when it
    /// is open.
    pub fn toggle_shotbar(self: &Rc<Self>) {
        self.toggle_panel(Surface::ScreenshotBar, self.main_monitor());
    }

    /// What the page shows now.
    fn shotbar_event(&self) -> Event {
        Event::ShotBar {
            recording: self.recorder.borrow().is_recording(),
            // Window mode waits for the shell to know window geometry.
            window: false,
        }
    }

    /// The page is ready (or shows again).
    pub(super) fn shotbar_opened(self: &Rc<Self>) {
        self.emit_to(Surface::ScreenshotBar, &self.shotbar_event());
    }

    /// The bar closed: its view is freed soon (0 at rest).
    pub(super) fn shotbar_closed(self: &Rc<Self>) {
        let host = Rc::downgrade(self);
        glib::timeout_add_local_once(FREE_SOON, move || {
            if let Some(host) = host.upgrade() {
                host.free_panel_view(Surface::ScreenshotBar);
            }
        });
    }

    fn close_shotbar(self: &Rc<Self>) {
        if let Some((w, _)) = self.panel_entry(Surface::ScreenshotBar) {
            self.hide_panel(&w);
        }
    }

    pub(super) fn shotbar_call(
        self: &Rc<Self>,
        surface: Surface,
        call: Call,
    ) -> Result<Value, String> {
        if surface != Surface::ScreenshotBar {
            return Err(ONLY_IN_SHOTBAR.to_owned());
        }
        match call {
            Call::CaptureStart { mode } => match mode {
                // The page draws its drag overlay; the picture comes with
                // CaptureRect.
                CaptureMode::Area => Ok(json!(true)),
                CaptureMode::Window => Err(WINDOW_NOT_READY.to_owned()),
                CaptureMode::Screen => {
                    self.close_shotbar();
                    self.take_screenshot_after(HIDE_WAIT, None);
                    Ok(json!(true))
                }
                CaptureMode::Record => {
                    self.start_recording()?;
                    self.close_shotbar();
                    Ok(json!(true))
                }
            },
            Call::CaptureRect {
                x,
                y,
                width,
                height,
            } => {
                // An empty drag saves nothing and leaves the bar as it is.
                if width == 0 || height == 0 {
                    return Err("Drag across the part of the screen to keep.".to_owned());
                }
                self.close_shotbar();
                self.take_screenshot_after(HIDE_WAIT, Some((x, y, width, height)));
                Ok(json!(true))
            }
            Call::CaptureStopRecording => {
                self.close_shotbar();
                self.stop_recording(Why::User);
                Ok(json!(true))
            }
            _ => Err(ONLY_IN_SHOTBAR.to_owned()),
        }
    }

    /// The main screen's connector name, when it has one.
    fn main_output_name(&self) -> Option<String> {
        self.main_monitor()
            .and_then(|m| m.connector())
            .map(|c| c.to_string())
    }

    /// Whether a screen called `name` is connected now.
    fn head_present(name: &str) -> bool {
        gdk::Display::default().is_some_and(|d| {
            d.monitors()
                .iter::<gdk::Monitor>()
                .filter_map(Result::ok)
                .any(|m| m.connector().is_some_and(|c| c.as_str() == name))
        })
    }

    /// The menu bar's "looking" dot follows whether a recording is running.
    fn sync_recording_dot(&self) {
        let on = self.recorder.borrow().is_recording();
        if self.menubar.borrow_mut().set_recording(on) {
            self.menubar_changed();
        }
    }

    fn start_recording(self: &Rc<Self>) -> Result<(), String> {
        if self.recorder.borrow().is_recording() {
            return Err(ALREADY_RECORDING.to_owned());
        }
        let output = self.main_output_name().ok_or(NO_SCREEN)?;
        // Only a screen that is connected now is recorded.
        if !Self::head_present(&output) {
            return Err(NO_SCREEN.to_owned());
        }
        self.recorder
            .borrow_mut()
            .start(&output, &videos_dir())
            .map_err(|e| {
                eprintln!("pikko-shell: no recording: {e}");
                let why = match e {
                    RecError::Busy => ALREADY_RECORDING,
                    RecError::NoRecorder => NO_RECORDER,
                    _ => NOT_RECORDED,
                };
                why.to_owned()
            })?;
        self.emit_to(Surface::ScreenshotBar, &self.shotbar_event());
        self.sync_recording_dot();
        self.watch_recording();
        self.notifications.notify(recorder::plain_notification(
            "Recording the screen",
            "Press Shift+Print and choose Stop to finish.",
        ));
        Ok(())
    }

    /// Checks a running recording once a second: ended by itself, its
    /// screen gone, or too long.
    fn watch_recording(self: &Rc<Self>) {
        let host = Rc::downgrade(self);
        glib::timeout_add_seconds_local(WATCH_EVERY, move || {
            let Some(host) = host.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let (gone, long, output) = {
                let r = host.recorder.borrow();
                if !r.is_recording() {
                    return glib::ControlFlow::Break;
                }
                (
                    r.output().is_none_or(|o| !Self::head_present(o)),
                    r.too_long(),
                    r.output().map(str::to_owned),
                )
            };
            let ended = host.recorder.borrow_mut().reap();
            if let Some(run) = ended {
                // The recorder ended by itself (its screen went, or it
                // failed): the file is finalised as far as it got.
                host.sync_recording_dot();
                host.report_end(Some(run), Why::ScreenGone);
                host.emit_to(Surface::ScreenshotBar, &host.shotbar_event());
                return glib::ControlFlow::Break;
            }
            if gone || output.is_none() {
                host.stop_recording(Why::ScreenGone);
                return glib::ControlFlow::Break;
            }
            if long {
                host.stop_recording(Why::TooLong);
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    }

    /// The screen locked: a recording stops (see [`Host::stop_recording`]).
    pub fn stop_recording_for_lock(self: &Rc<Self>) {
        self.stop_recording(Why::Lock);
    }

    /// Stops the recording that is running (nothing when none is): SIGINT,
    /// then the file is finalised off the main loop, then the notification.
    fn stop_recording(self: &Rc<Self>, why: Why) {
        let run = self.recorder.borrow_mut().take();
        if run.is_none() {
            return;
        }
        self.emit_to(Surface::ScreenshotBar, &self.shotbar_event());
        self.sync_recording_dot();
        self.report_end(run, why);
    }

    /// Finishes `run` (waits for its file) off the main loop, then says how
    /// it ended.
    fn report_end(self: &Rc<Self>, run: Option<recorder::Running>, why: Why) {
        let Some(run) = run else { return };
        let host = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let done = gio::spawn_blocking(move || run.stop()).await;
            let Some(host) = host.upgrade() else { return };
            let saved = match done {
                Ok(Ok(Finished::Saved(path))) => Some(path),
                Ok(Ok(Finished::Empty)) => None,
                Ok(Err(e)) => {
                    eprintln!("pikko-shell: the recording didn't finish: {e}");
                    None
                }
                Err(_) => None,
            };
            let name = saved
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned());
            match (saved, name) {
                // Stopped because its screen went: a plain notification.
                (Some(_), Some(name)) if why == Why::ScreenGone => {
                    host.notifications.notify(recorder::plain_notification(
                        "Recording stopped",
                        &format!(
                            "The screen was disconnected. What was recorded is saved as {name}."
                        ),
                    ));
                }
                (None, _) if why == Why::ScreenGone => {
                    host.notifications.notify(recorder::plain_notification(
                        "Recording stopped",
                        "The screen was disconnected.",
                    ));
                }
                (Some(path), Some(name)) => {
                    host.notifications.notify_own(
                        recorder::saved_notification(&name),
                        move |action| {
                            if action != recorder::OPEN_ACTION {
                                return;
                            }
                            let path = path.clone();
                            glib::MainContext::default().spawn_local(async move {
                                if let Err(e) = crate::services::apps::open_file(&path).await {
                                    eprintln!("pikko-shell: the recording didn't open: {e:?}");
                                }
                            });
                        },
                    );
                }
                _ => {
                    host.notifications.notify(recorder::plain_notification(
                        recorder::NOT_SAVED,
                        "Nothing was recorded.",
                    ));
                }
            }
        });
    }

    /// The main screen's picture (cut to `crop`, in the screen's logical
    /// pixels, when given) after `wait`, saved like Print's.
    fn take_screenshot_after(self: &Rc<Self>, wait: Duration, crop: Option<Rect>) {
        let host = Rc::downgrade(self);
        glib::timeout_add_local_once(wait, move || {
            if let Some(host) = host.upgrade() {
                host.take_screenshot(crop);
            }
        });
    }

    /// Print's code path, with an optional crop: the capture and the file
    /// are made off the main loop; the picture goes nowhere else.
    pub(super) fn take_screenshot(self: &Rc<Self>, crop: Option<Rect>) {
        let monitor = self.main_monitor();
        let output = monitor
            .as_ref()
            .and_then(|m| m.connector())
            .map(|c| c.to_string());
        let logical = monitor.as_ref().map_or((0, 0), |m| {
            let g = m.geometry();
            (g.width().max(0) as u32, g.height().max(0) as u32)
        });
        let pictures = glib::user_special_dir(glib::UserDirectory::Pictures)
            .unwrap_or_else(|| glib::home_dir().join("Pictures"));
        let host = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let saved = gio::spawn_blocking(move || {
                let mut png = capture::screenshot(output.as_deref()).map_err(|e| e.to_string())?;
                if let Some(rect) = crop {
                    png = capture::crop_png(&png, rect, logical).map_err(|e| e.to_string())?;
                }
                screenshot::save(&pictures, &png, screenshot::now()).map_err(|e| e.to_string())
            })
            .await;
            let Some(host) = host.upgrade() else { return };
            host.screenshot_saved(saved);
        });
    }
}
