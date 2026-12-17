//! The menu bar's sharing dot (reason `Shared`): on while another program
//! is sharing the screen through the portal.
//!
//! No polling: `pw-dump --monitor` (fixed arguments, nothing from the
//! network) is kept running and writes only when PipeWire's registry
//! changes. Its output is never parsed; each burst of writes just triggers
//! one `pw-dump` look ([`screen_shared_now`]), after a short settling wait
//! and at most once per [`MIN_GAP`]. A failed or slow look counts as not
//! sharing. When the monitor ends (PipeWire restarted) the dot goes off and
//! it is started again with a growing wait.

use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk4::prelude::*;
use gtk4::{gio, glib};

use super::Host;
use crate::services::computer_control::screen_shared_now;

/// How long a burst of registry changes settles before one look.
const SETTLE: Duration = Duration::from_millis(400);
/// The least time between two looks.
const MIN_GAP: Duration = Duration::from_secs(2);
/// First and last wait before the monitor is started again.
const RESTART_FIRST: Duration = Duration::from_secs(2);
const RESTART_MAX: Duration = Duration::from_secs(60);

impl Host {
    /// Starts the watch (once, at startup; it ends with the shell).
    pub fn start_share_dot(self: &Rc<Self>) {
        // Test hooks only: PIKKO_PW_DUMP is a fixture file that nothing
        // writes events for, so it is looked at on a timer.
        #[cfg(feature = "test-hooks")]
        if std::env::var_os("PIKKO_PW_DUMP").is_some() {
            let host = Rc::downgrade(self);
            glib::timeout_add_local(Duration::from_secs(5), move || {
                let Some(host) = host.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                glib::MainContext::default().spawn_local(async move { look(&host).await });
                glib::ControlFlow::Continue
            });
            return;
        }
        let host = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move { watch(host).await });
    }
}

/// One look: sets the dot to what `pw-dump` says now.
async fn look(host: &Rc<Host>) {
    let shared = screen_shared_now().await;
    if host.menubar.borrow_mut().set_shared(shared) {
        host.menubar_changed();
    }
}

/// Runs the monitor for as long as the shell lives.
async fn watch(host: Weak<Host>) {
    let mut wait = RESTART_FIRST;
    loop {
        let Some(h) = host.upgrade() else { return };
        let proc = match gio::Subprocess::newv(
            &[
                std::ffi::OsStr::new("pw-dump"),
                std::ffi::OsStr::new("--monitor"),
            ],
            gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
        ) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("pikko-shell: pw-dump can't run ({e}); sharing can't be watched");
                return;
            }
        };
        let Some(out) = proc.stdout_pipe() else {
            return;
        };
        look(&h).await;
        drop(h);
        // One task only reads and throws the output away (a pipe nobody
        // reads would stall pw-dump); it wakes the looker, with one pending
        // wake-up at most.
        let (wake, woken) = async_channel::bounded::<()>(1);
        glib::MainContext::default().spawn_local(async move {
            while let Ok(bytes) = out.read_bytes_future(64 * 1024, glib::Priority::LOW).await {
                if bytes.is_empty() {
                    break;
                }
                let _ = wake.try_send(());
            }
            // The sender drops here: the looker sees the end.
        });
        let mut looked = std::time::Instant::now();
        let mut got_any = false;
        while woken.recv().await.is_ok() {
            got_any = true;
            // Let the burst settle, and keep the gap between looks.
            glib::timeout_future(SETTLE).await;
            let gap = MIN_GAP.saturating_sub(looked.elapsed());
            if !gap.is_zero() {
                glib::timeout_future(gap).await;
            }
            // Anything written from now on wakes the next look.
            let _ = woken.try_recv();
            let Some(h) = host.upgrade() else {
                proc.force_exit();
                return;
            };
            look(&h).await;
            looked = std::time::Instant::now();
        }
        proc.force_exit();
        if let Some(h) = host.upgrade() {
            // Nothing is known to be shared while PipeWire is away.
            if h.menubar.borrow_mut().set_shared(false) {
                h.menubar_changed();
            }
        }
        if got_any {
            wait = RESTART_FIRST;
        }
        glib::timeout_future(wait).await;
        wait = (wait * 2).min(RESTART_MAX);
    }
}
