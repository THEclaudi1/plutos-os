//! The command bar's keyboard safety and its file searches (design 9.2.8;
//! Task 13's ruling I5: no page-only release, a hung web process never
//! keeps the keyboard).
//!
//! The bar holds the keyboard exclusively, so the host sees Esc first and
//! closes the bar itself ([`EscKeys`]), unless the page has said its
//! Actions menu (or snippet editor) is open: then Esc goes to the page,
//! which closes the menu, and the host closes the bar anyway if the page
//! hasn't said the menu is closed within [`ESC_GRACE`], or at a second Esc
//! within [`DOUBLE_ESC`].
//!
//! At most one search reads files (recent files, the name search) at a
//! time ([`OneSearch`]): a query typed meanwhile waits, and a newer one
//! replaces it, so fast typing never piles work up on GIO's blocking pool.

use std::time::{Duration, Instant};

use pikko_bridge::WindowView;

use crate::appmatch::{AppEntry, match_app};
use crate::dock::fallback_name;
use crate::launcher::MAX_TITLE;
use crate::menubar::{MAX_APP_NAME, plain_text};
use crate::toplevel::Toplevel;

/// How long a page with its Actions menu open has to close the menu on Esc
/// before the host closes the bar itself. A working page answers in a few
/// milliseconds (one key event, one bridge message), tens under load;
/// 300 ms is ample for that and still short enough that Esc feels
/// immediate on a hung page.
pub const ESC_GRACE: Duration = Duration::from_millis(300);

/// A second Esc this soon after the first closes the bar whatever the page
/// last said about its menu (Task 21's review): a page that keeps saying
/// "menu open" can never hold the keyboard.
pub const DOUBLE_ESC: Duration = Duration::from_secs(1);

/// What the host does with one Esc while the bar is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Escape {
    /// Close the bar now (the page never sees this Esc).
    CloseNow,
    /// Let the page close its menu; close the bar after [`ESC_GRACE`] if
    /// the page doesn't say the menu closed. `start_timer` is false while
    /// the timer of an earlier Esc still runs (a held Esc repeats: the
    /// repeats never put the close off).
    PageFirst { start_timer: bool },
}

/// Esc presses on the bar since it opened: when the last one came, and
/// whether a fallback timer runs.
#[derive(Debug, Default)]
pub struct EscKeys {
    last: Option<Instant>,
    timer: bool,
}

impl EscKeys {
    /// Esc at `now`, the page having last said its menu is `menu_open`.
    pub fn press(&mut self, now: Instant, menu_open: bool) -> Escape {
        let again = self
            .last
            .replace(now)
            .is_some_and(|t| now.saturating_duration_since(t) < DOUBLE_ESC);
        if again || !menu_open {
            return Escape::CloseNow;
        }
        let start_timer = !std::mem::replace(&mut self.timer, true);
        Escape::PageFirst { start_timer }
    }

    /// The fallback timer fired, or was stopped (the page said its menu
    /// closed).
    pub fn timer_done(&mut self) {
        self.timer = false;
    }

    /// The bar closed: the next Esc is a first one.
    pub fn reset(&mut self) {
        *self = EscKeys::default();
    }
}

/// Windows mode: the app windows whose title or app name contains `query`
/// (any case; all when blank), in the order they opened. A window is named
/// after its installed app (as the dock names it), else its app id's last
/// part; its title is outside text, made plain and short. Nothing here
/// goes to agentd.
pub fn window_views(windows: &[Toplevel], apps: &[AppEntry], query: &str) -> Vec<WindowView> {
    let q = query.trim().to_lowercase();
    windows
        .iter()
        .map(|w| {
            let app = match_app(&w.app_id, apps)
                .and_then(|id| apps.iter().find(|a| a.id == id))
                .map(|a| plain_text(&a.name, MAX_APP_NAME))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| fallback_name(w.app_id.trim()));
            let title = plain_text(&w.title, MAX_TITLE);
            WindowView {
                id: w.id,
                title: if title.is_empty() { app.clone() } else { title },
                app,
                active: w.activated,
                minimised: w.minimised,
                maximised: w.maximised,
            }
        })
        .filter(|v| {
            q.is_empty() || v.title.to_lowercase().contains(&q) || v.app.to_lowercase().contains(&q)
        })
        .collect()
}

/// What a search should do about reading files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    /// Nothing else is reading: read now (then call [`OneSearch::done`]).
    Run,
    /// Another search is reading: wait. `dropped` is the search that was
    /// waiting before and is now replaced (it reads nothing).
    Wait { dropped: Option<u32> },
}

/// One file search at a time; of those that wait, only the newest.
#[derive(Debug, Default)]
pub struct OneSearch {
    running: bool,
    waiting: Option<u32>,
}

impl OneSearch {
    /// Search `id` wants to read files.
    pub fn request(&mut self, id: u32) -> Turn {
        if !self.running {
            self.running = true;
            return Turn::Run;
        }
        Turn::Wait {
            dropped: self.waiting.replace(id),
        }
    }

    /// The reading search finished: the waiting one, if any, runs next
    /// (and is now the one reading).
    pub fn done(&mut self) -> Option<u32> {
        let next = self.waiting.take();
        self.running = next.is_some();
        next
    }

    pub fn is_running(&self) -> bool {
        self.running
    }
}
