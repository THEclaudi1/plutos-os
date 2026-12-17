//! The Bin's side of the host (design 9.2.2): the purge pass (at start and
//! daily) and opening the Bin, which lives in Files (the Bin window is
//! gone). The file work itself is [`pikko_shell_core::bin`]'s, run off the
//! main loop; the list, Restore, Empty Bin and "Moved by Pikko" are Files'
//! own calls over the same `bin.rs`.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::SystemTime;

use gtk4::prelude::*;
use gtk4::{gio, glib};
use pikko_shell_core::bin::{self, DAY, Journal, TrashDir};

use super::Host;
use crate::services::apps;

/// `$XDG_STATE_HOME` (`~/.local/state` by default).
pub fn state_home() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| glib::home_dir().join(".local/state"))
}

/// The user's trash folders, as Files lists them and the Bin icon counts
/// them: the home trash, and `.Trash-$UID` at the top of each mounted drive
/// GIO lists (each checked by `bin::user_trash_dirs`). The shared
/// `.Trash/$UID` form is in neither.
pub fn trash_dirs() -> Vec<TrashDir> {
    let mounts: Vec<PathBuf> = gio::VolumeMonitor::get()
        .mounts()
        .iter()
        .filter_map(|m| m.root().path())
        .collect();
    bin::user_trash_dirs(&glib::user_data_dir().join("Trash"), &mounts)
}

/// How many items Files' Bin lists (off the main loop).
pub async fn item_count() -> u64 {
    let dirs = trash_dirs();
    gio::spawn_blocking(move || bin::list(&dirs).len() as u64)
        .await
        .unwrap_or(0)
}

/// Pikko's journal of items being removed.
fn journal() -> Journal {
    Journal::in_state(&state_home())
}

/// Whether systemd says the clock is synchronised.
fn clock_synced() -> bool {
    std::path::Path::new(bin::TIME_SYNCED_FILE).exists()
}

/// When Pikko first started, while the clock is trusted (`None`: purging
/// is held, and no item says when it goes).
fn trusted_first_start(now: SystemTime) -> Option<SystemTime> {
    let synced = clock_synced();
    if !bin::clock_trusted(now, synced) {
        return None;
    }
    bin::first_start(&state_home(), now, synced)
}

impl Host {
    /// The purge pass now, then once a day.
    pub fn start_bin_purge(self: &Rc<Self>) {
        self.bin_purge();
        let host = Rc::downgrade(self);
        let every = u32::try_from(DAY).unwrap_or(u32::MAX);
        glib::timeout_add_seconds_local(every, move || match host.upgrade() {
            Some(host) => {
                host.bin_purge();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
    }

    /// Deletes for good the items binned since Pikko first started and more
    /// than 30 days ago (see `pikko_shell_core::bin`), off the main loop.
    /// Held until the clock is trusted (the daily pass tries again).
    fn bin_purge(self: &Rc<Self>) {
        let dirs = trash_dirs();
        glib::MainContext::default().spawn_local(async move {
            let gone = gio::spawn_blocking(move || {
                let now = SystemTime::now();
                match trusted_first_start(now) {
                    Some(first) => bin::purge(&dirs, first, now, &journal()),
                    None => {
                        eprintln!("pikko-shell: the clock isn't trusted yet; the Bin isn't purged");
                        0
                    }
                }
            })
            .await
            .unwrap_or(0);
            if gone > 0 {
                eprintln!("pikko-shell: {gone} item(s) older than 30 days left the Bin");
            }
        });
    }

    /// Opens the Bin: Files' **Bin** desktop action
    /// (`pikko-app files --place bin`). Files has the question for Empty
    /// Bin; this never deletes anything.
    pub fn open_bin_window(self: &Rc<Self>) {
        glib::MainContext::default().spawn_local(async move {
            if let Err(e) = apps::launch_action("org.pikkoos.Files.desktop", "Bin").await {
                eprintln!("pikko-shell: the Bin didn't open: {e:?}");
            }
        });
    }
}
