//! Hidden apps (ruling 5): after the built-in apps' windows have all been
//! minimised for two minutes the shell calls the app's exported GAction
//! `hidden` with `true` (the app releases its web process and keeps its
//! state), and with `false` at once on restore. Only the four fixed names
//! of [`pikko_shell_core::hidden::APPS`] are ever called, with the one
//! action, over `org.gtk.Actions.Activate`; no bus activation.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk4::prelude::*;
use gtk4::{gio, glib};
use pikko_shell_core::hidden::{APPS, HIDE_AFTER, HiddenTracker, all_minimised};

use super::Host;

/// The wait: two minutes. A test build reads `PIKKO_HIDE_AFTER_S`.
pub(super) fn hide_after() -> Duration {
    #[cfg(feature = "test-hooks")]
    if let Some(s) = std::env::var("PIKKO_HIDE_AFTER_S")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    {
        return Duration::from_secs(s);
    }
    HIDE_AFTER
}

pub(super) fn tracker() -> HiddenTracker {
    HiddenTracker::with_hide_after(hide_after())
}

impl Host {
    /// The windows changed: tell the tracker, say `hidden false` to any app
    /// that came back, and keep the timer running while one is minimised.
    pub(super) fn hidden_windows_changed(self: &Rc<Self>) {
        let now = Instant::now();
        let restored: Vec<(String, bool)> = {
            let windows = self.windows.borrow();
            let mut hidden = self.hidden.borrow_mut();
            APPS.iter()
                .filter_map(|app| {
                    let all = all_minimised(windows.all(), app).unwrap_or(false);
                    hidden.on_toplevel(app, all, now)
                })
                .collect()
        };
        for (app, hide) in restored {
            set_hidden(&app, hide);
        }
        self.hidden_timer();
    }

    /// One timer, set for the next app due (an earlier one never appears
    /// later: every wait is the same length).
    fn hidden_timer(self: &Rc<Self>) {
        if self.hidden_ticking.get() {
            return;
        }
        let Some(wait) = self.hidden.borrow().next_due(Instant::now()) else {
            return;
        };
        self.hidden_ticking.set(true);
        let host = Rc::downgrade(self);
        glib::timeout_add_local_once(wait + Duration::from_millis(20), move || {
            let Some(host) = host.upgrade() else { return };
            host.hidden_ticking.set(false);
            let due = host.hidden.borrow().due(Instant::now());
            for (app, hide) in due {
                set_hidden(&app, hide);
            }
            host.hidden_timer();
        });
    }
}

/// `org.gtk.Actions.Activate("hidden", [hide], {})` on `app`'s own name and
/// path. Only names of [`APPS`] come here (the tracker gives no other). An
/// app that isn't running is not started.
fn set_hidden(app: &str, hide: bool) {
    debug_assert!(APPS.contains(&app));
    let name = app.to_owned();
    let path = format!("/{}", app.replace('.', "/"));
    glib::MainContext::default().spawn_local(async move {
        let Ok(conn) = gio::bus_get_future(gio::BusType::Session).await else {
            return;
        };
        let param = glib::Variant::array_from_iter_with_type(
            glib::VariantTy::VARIANT,
            [glib::Variant::from(hide).to_variant()],
        );
        let platform = glib::VariantDict::new(None).end();
        let args = glib::Variant::tuple_from_iter(["hidden".to_variant(), param, platform]);
        if let Err(e) = conn
            .call_future(
                Some(&name),
                &path,
                "org.gtk.Actions",
                "Activate",
                Some(&args),
                None,
                gio::DBusCallFlags::NO_AUTO_START,
                5_000,
            )
            .await
        {
            // The app closed meanwhile, which is fine.
            eprintln!("pikko-shell: hidden={hide} for {name}: {e}");
        }
    });
}
