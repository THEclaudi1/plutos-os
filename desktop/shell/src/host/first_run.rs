//! First-run's side of the host (design 9.1.4; R2, R8, R15, R18).
//!
//! - **The gate** ([`Host::start_first_run`]): at start the saved state
//!   decides. In `Steps` an overlay opens on every output (the page and the
//!   native key field on the main one, a wallpaper cover on each other
//!   one; hotplug runs it again). In `Tour` there is no overlay and the dock
//!   gets its chip. In `Done` nothing happens. Under test hooks
//!   `PIKKO_NO_FIRST_RUN=1` suppresses the whole gate.
//! - **The calls** (namespace `FirstRun`): each changes the saved state
//!   first (written atomically), then the screen. Only the first-run page
//!   makes them, except `FirstRunTourDone`, which only the dock makes.
//! - **The key** is typed into a native field the page cannot read.
//!   `FirstRunSaveKey` has no arguments: the host reads the field, clears it
//!   and hands the text to agentd. The text is never stored, logged, put in
//!   an event or kept after the request. Skip, Back, leaving the screen and
//!   closing the overlay all clear the field.

use std::rc::Rc;
use std::time::Duration;

use gtk4::prelude::*;
use gtk4::{gdk, gio, glib};
use pikko_bridge::{AiPlaces, Call, Event, NativeSlot, Surface};
use pikko_ipc::{Request, Response};
use pikko_shell_core::test_state::{FirstRunInfo, SurfaceInfo};
use pikko_signin_core::firstrun::{FirstRunPhase, FirstRunState, FirstRunStep};
use secrecy::SecretString;
use serde_json::{Value, json};

use super::{Host, NOT_SAVED, current_monitors, layer, native};
use crate::native::wallpaper::{WallpaperSurface, Wallpapers};
use crate::services::{firstrun_store, timezone};
use crate::surfaces::firstrun::{
    self as screens, CAPS, COVER_NAMESPACE, DEFAULT_CAP, TOUR_CHIP, places_to_core,
};

/// When the overlay is missing (its screen went and the compositor closed
/// it), it is made again this soon, if the screens did not already do it.
const REOPEN_AFTER: Duration = Duration::from_millis(500);

const NOT_NOW: &str = "That isn't done from here.";
const OVER: &str = "First-run is over.";
const NOT_THIS_SCREEN: &str = "That isn't on this screen.";
const CAP_CHOICES: &str = "Choose $2, $5 or $10 a month.";
const NO_KEY: &str = "Type or paste your key first.";
const KEY_BUSY: &str = "Plutos is already saving a key.";
const KEY_NOT_SAVED: &str = "Plutos couldn't save the key. Try again.";
const CAP_NOT_SAVED: &str =
    "The key is saved, but Plutos couldn't set the monthly limit. Choose it again.";

/// What the host keeps for first-run.
#[derive(Default)]
pub struct FirstRunHost {
    /// The saved state; `None` until the gate has run (or while it is
    /// suppressed).
    state: Option<FirstRunState>,
    /// timedated's zone, shown read-only on the Privacy screen.
    time_zone: String,
    /// The words of the last refusal, shown until the next change.
    error: Option<String>,
    /// The covers on every output but the page's.
    covers: Vec<WallpaperSurface>,
    /// The dock's chip as last sent (`None`: cleared), and how many
    /// `TourHint` events the host has sent.
    chip: Option<String>,
    hints_sent: u32,
    /// The key field's Enter is connected to saving (once per page).
    submit_hooked: bool,
    /// A key is on its way to agentd.
    saving: bool,
    /// The timer that looks at the screens again after the overlay closed.
    retry: Option<glib::SourceId>,
}

/// The installer's launcher (os/live/pikko-install.desktop), live image only.
const INSTALLER_APP: &str = "pikko-install.desktop";

impl Host {
    /// The gate (R18). Call once, after the screens are watched.
    pub fn start_first_run(self: &Rc<Self>) {
        #[cfg(feature = "test-hooks")]
        if std::env::var("PIKKO_NO_FIRST_RUN").as_deref() == Ok("1") {
            return;
        }
        // "Try Pikko" from the USB stick: nothing chosen there is kept, and the person
        // came to look around, so the setup screens wait for the installed system.
        let cmdline = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
        if crate::services::lockmgr::is_live(&cmdline) {
            // "Install Plutos OS" in the boot menu: the installer opens at once. When it is
            // closed the person is in the normal live session behind it.
            if crate::services::lockmgr::wants_installer(&cmdline) {
                glib::MainContext::default().spawn_local(async {
                    if let Err(e) = crate::services::apps::launch(INSTALLER_APP).await {
                        eprintln!("pikko-shell: the installer did not start: {e:?}");
                    }
                });
            }
            return;
        }
        let state = firstrun_store::load();
        let (overlay, tour) = (state.overlay_wanted(), state.tour_wanted());
        self.first_run.borrow_mut().state = Some(state);
        if tour {
            self.send_tour_hint(Some(TOUR_CHIP.to_owned()));
        }
        if overlay {
            self.sync_first_run(&current_monitors());
            let host = Rc::downgrade(self);
            glib::MainContext::default().spawn_local(async move {
                let zone = timezone::read().await;
                if let Some(host) = host.upgrade() {
                    host.first_run.borrow_mut().time_zone = zone;
                    host.first_run_changed();
                }
            });
        }
    }

    /// Keeps the overlay on every output as the screens come and go: the
    /// page on the main one (moved when it goes), a cover on each other one.
    pub(super) fn sync_first_run(self: &Rc<Self>, current: &[gdk::Monitor]) {
        let wanted = self
            .first_run
            .borrow()
            .state
            .as_ref()
            .is_some_and(FirstRunState::overlay_wanted);
        if !wanted {
            return;
        }
        let Some(main) = self.main_of(current) else {
            return;
        };
        let page = self
            .open
            .borrow()
            .iter()
            .find(|o| o.surface == Surface::FirstRun)
            .map(|o| o.window.clone());
        let in_place = page
            .as_ref()
            .is_some_and(|w| layer::layer_monitor(w).as_ref() == Some(&main));
        if !in_place {
            if let Some(w) = page {
                // Its key field goes with it; nothing typed is kept.
                w.close();
            }
            self.open_first_run_page(&main);
        }
        let mut fr = self.first_run.borrow_mut();
        fr.covers.retain(|c| {
            let keep = current.contains(c.monitor()) && c.monitor() != &main;
            if !keep {
                c.close();
            }
            keep
        });
        for m in current.iter().filter(|m| *m != &main) {
            if !fr.covers.iter().any(|c| c.monitor() == m) {
                fr.covers
                    .push(Wallpapers::attach_cover(&self.app, m, COVER_NAMESPACE));
            }
        }
    }

    fn open_first_run_page(self: &Rc<Self>, main: &gdk::Monitor) {
        let geo = main.geometry();
        let size = (geo.width().max(1), geo.height().max(1));
        let w = self.open_web(Surface::FirstRun, &screens::spec(main), size, "");
        self.first_run.borrow_mut().submit_hooked = false;
        let host = Rc::downgrade(self);
        w.connect_close_request(move |_| {
            if let Some(host) = host.upgrade() {
                host.first_run_reopen_soon();
            }
            glib::Propagation::Proceed
        });
    }

    /// The overlay closed: unless first-run is over, look at the screens
    /// again soon (a no-op when it is back by then).
    fn first_run_reopen_soon(self: &Rc<Self>) {
        let wanted = {
            let fr = self.first_run.borrow();
            fr.retry.is_none() && fr.state.as_ref().is_some_and(FirstRunState::overlay_wanted)
        };
        if !wanted {
            return;
        }
        let host = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(REOPEN_AFTER, move || {
            if let Some(host) = host.upgrade() {
                host.first_run.borrow_mut().retry = None;
                host.sync_first_run(&current_monitors());
            }
        });
        self.first_run.borrow_mut().retry = Some(id);
    }

    /// The overlay and its covers go (the tour has begun, or first-run
    /// ended): the page, its view and its fields are freed.
    fn first_run_free(&self) {
        let retry = self.first_run.borrow_mut().retry.take();
        if let Some(id) = retry {
            id.remove();
        }
        self.first_run_clear_key();
        let pages: Vec<gtk4::Window> = self
            .open
            .borrow()
            .iter()
            .filter(|o| o.surface == Surface::FirstRun)
            .map(|o| o.window.clone())
            .collect();
        for w in pages {
            w.close();
        }
        let covers = std::mem::take(&mut self.first_run.borrow_mut().covers);
        for c in covers {
            c.close();
        }
    }

    /// The page's native fields.
    fn first_run_native(&self) -> Option<Rc<native::NativeSurface>> {
        self.open
            .borrow()
            .iter()
            .find(|o| o.surface == Surface::FirstRun)
            .and_then(|o| o.native.clone())
    }

    /// Empties the key field and takes it off the page.
    fn first_run_clear_key(&self) {
        if let Some(n) = self.first_run_native() {
            if let Some(f) = n.field(NativeSlot::Key) {
                f.entry().set_text("");
            }
            n.slots().remove(NativeSlot::Key);
        }
    }

    /// What the page shows now.
    fn first_run_view(&self) -> Option<Event> {
        let fr = self.first_run.borrow();
        let state = fr.state.as_ref()?;
        Some(Event::FirstRun(screens::view(
            state,
            &fr.time_zone,
            fr.error.clone(),
        )))
    }

    fn first_run_changed(&self) {
        if let Some(ev) = self.first_run_view() {
            self.emit_to(Surface::FirstRun, &ev);
        }
    }

    /// The page's view is ready: give it everything it shows.
    pub(super) fn first_run_ready(&self, window: &gtk4::Window) {
        if let Some(ev) = self.first_run_view() {
            self.emit_to_window(window, &ev);
        }
    }

    /// The dock's page is ready: the chip, if the tour is on.
    pub(super) fn first_run_dock_ready(&self, window: &gtk4::Window) {
        let chip = self.first_run.borrow().chip.clone();
        if chip.is_some() {
            self.emit_to_window(window, &Event::TourHint { chip });
        }
    }

    /// The dock's chip (`None` clears it). A dock that isn't ready yet gets
    /// the chip when it is ([`Host::first_run_dock_ready`]).
    fn send_tour_hint(&self, chip: Option<String>) {
        {
            let mut fr = self.first_run.borrow_mut();
            fr.chip = chip.clone();
            fr.hints_sent += 1;
        }
        let page = self.dock_page.borrow().clone();
        if let Some(w) = page {
            self.emit_to_window(&w, &Event::TourHint { chip });
        }
    }

    /// Changes the saved state with `f`, writes it, then follows a change of
    /// phase (the tour begins: the overlay goes and the chip shows).
    fn first_run_update(&self, f: impl FnOnce(&mut FirstRunState)) {
        let (before, after) = {
            let mut fr = self.first_run.borrow_mut();
            let Some(state) = fr.state.as_mut() else {
                return;
            };
            let before = state.phase;
            f(state);
            let after = state.phase;
            let saved = firstrun_store::save(state);
            fr.error = None;
            if let Err(e) = saved {
                eprintln!("pikko-shell: first-run state not saved: {e}");
            }
            (before, after)
        };
        match (before, after) {
            (FirstRunPhase::Steps, FirstRunPhase::Tour) => {
                self.first_run_free();
                self.send_tour_hint(Some(TOUR_CHIP.to_owned()));
            }
            (_, FirstRunPhase::Done) if before != after => self.send_tour_hint(None),
            _ => self.first_run_changed(),
        }
    }

    /// The words of a refusal, shown on the page; the same words come back
    /// as the call's error.
    fn first_run_refused(&self, words: impl Into<String>) -> Result<Value, String> {
        let words = words.into();
        self.first_run.borrow_mut().error = Some(words.clone());
        self.first_run_changed();
        Err(words)
    }

    /// The tour is on (the steps are over, the chip is not yet gone).
    pub(super) fn first_run_tour_on(&self) -> bool {
        self.first_run_phase() == Some(FirstRunPhase::Tour)
    }

    /// The home replaces the dock's tour chip: showing it ends the tour.
    pub(super) fn first_run_tour_over(&self) {
        self.first_run_update(FirstRunState::tour_done);
    }

    fn first_run_phase(&self) -> Option<FirstRunPhase> {
        self.first_run.borrow().state.as_ref().map(|s| s.phase)
    }

    fn first_run_step(&self) -> Option<FirstRunStep> {
        self.first_run.borrow().state.as_ref().map(|s| s.step)
    }

    /// Whether the page may draw the native `slot` now: only the key field,
    /// only on its screen.
    pub(super) fn first_run_slot_check(&self, slot: NativeSlot) -> Result<(), String> {
        if slot != NativeSlot::Key
            || self.first_run_phase() != Some(FirstRunPhase::Steps)
            || self.first_run_step() != Some(FirstRunStep::Key)
        {
            return Err(NOT_THIS_SCREEN.to_owned());
        }
        Ok(())
    }

    /// Makes Enter in the key field save the key (once per page).
    pub(super) fn first_run_hook_submit(self: &Rc<Self>) {
        if self.first_run.borrow().submit_hooked {
            return;
        }
        let Some(field) = self
            .first_run_native()
            .and_then(|n| n.field(NativeSlot::Key))
        else {
            return;
        };
        self.first_run.borrow_mut().submit_hooked = true;
        let host = Rc::downgrade(self);
        field.connect_submit(move |secret| {
            if let Some(host) = host.upgrade() {
                glib::MainContext::default().spawn_local(async move {
                    // The words are shown on the page by the refusal path.
                    let _ = host.first_run_save(Some(secret)).await;
                });
            }
        });
    }

    /// One call of the `FirstRun` namespace, from `surface`.
    pub(super) async fn first_run_call(
        self: Rc<Self>,
        surface: Surface,
        call: Call,
    ) -> Result<Value, String> {
        // The dock ends the tour and does nothing else of first-run's; the
        // page does the rest (and can only end the tour in the test rig:
        // while its steps run, `FirstRunTourDone` is refused below).
        if surface == Surface::Dock && call != Call::FirstRunTourDone {
            return Err(NOT_NOW.to_owned());
        }
        let Some(phase) = self.first_run_phase() else {
            return Err(OVER.to_owned());
        };
        let avail = screens::availability();
        match call {
            Call::FirstRunTourDone => {
                if phase != FirstRunPhase::Tour {
                    return Err(NOT_NOW.to_owned());
                }
                self.first_run_update(FirstRunState::tour_done);
                Ok(json!(true))
            }
            _ if phase != FirstRunPhase::Steps => Err(OVER.to_owned()),
            Call::FirstRunNext => {
                self.first_run_clear_key();
                self.first_run_update(|s| s.next(&avail));
                Ok(json!(true))
            }
            Call::FirstRunSkip => {
                self.first_run_clear_key();
                self.first_run_update(|s| s.skip(&avail));
                Ok(json!(true))
            }
            Call::FirstRunBack => {
                self.first_run_clear_key();
                self.first_run_update(|s| s.back(&avail));
                Ok(json!(true))
            }
            Call::FirstRunSetPlaces { places } => self.first_run_places(places).await,
            Call::FirstRunSetCap { usd } => self.first_run_cap(usd).await,
            Call::FirstRunSaveKey => self.first_run_save(None).await,
            Call::FirstRunLocation { on } => self.first_run_location(on),
            _ => Err(NOT_NOW.to_owned()),
        }
    }

    /// "Where may Pikko's AI run?": agentd's `SetDeviceOnly`; the choice is
    /// kept only once agentd has it.
    async fn first_run_places(&self, places: AiPlaces) -> Result<Value, String> {
        if self.first_run_step() != Some(FirstRunStep::Where) {
            return Err(NOT_THIS_SCREEN.to_owned());
        }
        let on = places == AiPlaces::DeviceOnly;
        match self.agent_request(Request::SetDeviceOnly { on }).await {
            Ok(Response::Done { .. }) => {}
            Ok(Response::Refused { message, .. } | Response::Error { message }) => {
                return self.first_run_refused(message);
            }
            Ok(_) => return self.first_run_refused(super::NOT_SWITCHED_AI),
            Err(e) => return self.first_run_refused(e.to_string()),
        }
        if self.first_run_phase() == Some(FirstRunPhase::Steps) {
            let places = places_to_core(places);
            self.first_run_update(|s| s.places = Some(places));
        }
        Ok(json!(true))
    }

    /// The monthly limit: 2, 5 or 10. It goes to agentd with the key; when
    /// a key is already saved it goes at once.
    async fn first_run_cap(&self, usd: u32) -> Result<Value, String> {
        if !CAPS.contains(&usd) {
            return self.first_run_refused(CAP_CHOICES);
        }
        if self.first_run_step() != Some(FirstRunStep::Key) {
            return Err(NOT_THIS_SCREEN.to_owned());
        }
        self.first_run_update(|s| s.cap_usd = Some(usd));
        let saved = self
            .first_run
            .borrow()
            .state
            .as_ref()
            .is_some_and(|s| s.key_saved);
        if saved && let Err(words) = self.first_run_send_cap(usd).await {
            return self.first_run_refused(words);
        }
        Ok(json!(true))
    }

    async fn first_run_send_cap(&self, usd: u32) -> Result<(), String> {
        match self
            .agent_request(Request::SetCloudCap { usd_per_month: usd })
            .await
        {
            Ok(Response::Done { .. }) => Ok(()),
            Ok(Response::Refused { message, .. } | Response::Error { message }) => Err(message),
            Ok(_) => Err(CAP_NOT_SAVED.to_owned()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Saves the key: `typed` is what Enter in the field gave; with `None`
    /// the host reads the field itself. Either way the field is empty
    /// before anything is sent, and the text lives only in the request.
    async fn first_run_save(&self, typed: Option<SecretString>) -> Result<Value, String> {
        if self.first_run_step() != Some(FirstRunStep::Key) {
            return Err(NOT_THIS_SCREEN.to_owned());
        }
        let key = match typed {
            Some(k) => k,
            None => {
                let Some(field) = self
                    .first_run_native()
                    .and_then(|n| n.field(NativeSlot::Key))
                else {
                    return self.first_run_refused(NO_KEY);
                };
                let text = field.entry().text();
                let secret = SecretString::from(text.to_string());
                drop(text);
                field.entry().set_text("");
                secret
            }
        };
        // A pasted key may carry a space or a newline at either end.
        let key = {
            use secrecy::ExposeSecret;
            let trimmed = key.expose_secret().trim();
            if trimmed.is_empty() {
                return self.first_run_refused(NO_KEY);
            }
            pikko_ipc::SecretString::new(trimmed.to_owned())
        };
        if std::mem::replace(&mut self.first_run.borrow_mut().saving, true) {
            return self.first_run_refused(KEY_BUSY);
        }
        let reply = self.agent_request(Request::SetCloudKey { key }).await;
        self.first_run.borrow_mut().saving = false;
        let message = match reply {
            Ok(Response::Done { message, .. }) => message,
            Ok(Response::Refused { message, .. } | Response::Error { message }) => {
                return self.first_run_refused(message);
            }
            Ok(_) => return self.first_run_refused(KEY_NOT_SAVED),
            Err(e) => return self.first_run_refused(e.to_string()),
        };
        let cap = self
            .first_run
            .borrow()
            .state
            .as_ref()
            .and_then(|s| s.cap_usd)
            .unwrap_or(DEFAULT_CAP);
        self.first_run_update(|s| s.key_saved = true);
        if let Err(words) = self.first_run_send_cap(cap).await {
            return self.first_run_refused(words);
        }
        Ok(json!({ "message": message }))
    }

    /// "Use my location for weather": only the GSettings key is written
    /// (and the saved state remembers the choice). The time zone shown next
    /// to it is read-only.
    fn first_run_location(&self, on: bool) -> Result<Value, String> {
        if self.first_run_step() != Some(FirstRunStep::Privacy) {
            return Err(NOT_THIS_SCREEN.to_owned());
        }
        let settings = gio::SettingsSchemaSource::default()
            .and_then(|source| source.lookup("org.pikkoos.shell", true))
            .map(|_| gio::Settings::new("org.pikkoos.shell"));
        let written = settings.is_some_and(|s| {
            s.set_string("location-for-weather", if on { "yes" } else { "no" })
                .is_ok()
        });
        if !written {
            return self.first_run_refused(NOT_SAVED);
        }
        self.first_run_update(|s| s.location_for_weather = Some(on));
        Ok(json!(true))
    }

    /// The covers, for the test hooks' list of surfaces.
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub(super) fn first_run_cover_infos(&self) -> Vec<SurfaceInfo> {
        self.first_run
            .borrow()
            .covers
            .iter()
            .map(|c| SurfaceInfo {
                kind: "first_run_cover".to_owned(),
                output: c.output(),
                visible: c.window().is_mapped(),
                has_view: false,
            })
            .collect()
    }

    /// First-run as the test hooks report it (never anything typed).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn first_run_info(&self) -> Option<FirstRunInfo> {
        let key_field_empty = self
            .first_run_native()
            .and_then(|n| n.field(NativeSlot::Key))
            .is_none_or(|f| f.entry().text().is_empty());
        let fr = self.first_run.borrow();
        let state = fr.state.as_ref()?;
        let name = |s: pikko_bridge::FirstRunStep| {
            serde_json::to_value(s)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default()
        };
        let view = screens::view(state, &fr.time_zone, None);
        Some(FirstRunInfo {
            phase: match state.phase {
                FirstRunPhase::Steps => "steps",
                FirstRunPhase::Tour => "tour",
                FirstRunPhase::Done => "done",
            }
            .to_owned(),
            step: name(screens::step_to_bridge(state.step)),
            key_saved: state.key_saved,
            key_field_empty,
            steps: view.steps.into_iter().map(name).collect(),
            tour_hints_sent: fr.hints_sent,
            tour_chip: fr.chip.clone(),
            covers: u32::try_from(fr.covers.len()).unwrap_or(u32::MAX),
        })
    }
}
