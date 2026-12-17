//! The low-disk notice.
//!
//! Every [`EVERY`] (and once at start) the free and total bytes of `/` and
//! of the filesystem holding `$HOME` go to a `DiskMonitor`
//! (`pikko_syscore::lowres`), which says when free space falls below
//! `max(2 GiB, 5%)`, once per crossing. The notice, "Your disk is nearly
//! full.", has **Free up space**, which runs `on_free_up` in the shell (it
//! emits `DockCannedAsk { FreeUpSpace }` to the dock, so the ask goes to
//! agentd like any other: asks first, with Undo). Notices follow Focus and
//! the lock's hold like any other.
//!
//! Test hook: `PIKKO_FREE_BYTES` and `PIKKO_TOTAL_BYTES` stand in for what
//! `statvfs` says (test-hooks builds only).

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gtk4::glib;
use pikko_shell_core::notify::Incoming;
use pikko_syscore::lowres::{DISK_ACTION, DISK_COPY, DiskMonitor};

use super::notifications::Server;

const EVERY: Duration = Duration::from_secs(5 * 60);
const FREE_KEY: &str = "free-up";

/// `(free, total)` bytes on the filesystem holding `path`; `(0, 0)` if it
/// can't be read.
fn stat(path: &Path) -> (u64, u64) {
    #[cfg(feature = "test-hooks")]
    {
        let env = |n: &str| std::env::var(n).ok()?.trim().parse::<u64>().ok();
        if let Some(t) = env("PIKKO_TOTAL_BYTES") {
            return (env("PIKKO_FREE_BYTES").unwrap_or(0).min(t), t);
        }
    }
    match rustix::fs::statvfs(path) {
        Ok(s) => (
            s.f_bavail.saturating_mul(s.f_frsize),
            s.f_blocks.saturating_mul(s.f_frsize),
        ),
        Err(_) => (0, 0),
    }
}

fn device(path: &Path) -> Option<u64> {
    rustix::fs::stat(path).ok().map(|s| s.st_dev)
}

pub struct Monitor {
    notifications: Rc<Server>,
    on_free_up: Rc<dyn Fn()>,
    /// One monitor per filesystem: `/`, and `$HOME`'s if it is another.
    watched: RefCell<Vec<(PathBuf, DiskMonitor)>>,
    /// The notice shown for the disk, updated rather than doubled.
    last: Cell<u32>,
}

impl Monitor {
    /// Starts checking. Keep the result as long as the shell runs.
    pub fn start(notifications: Rc<Server>, on_free_up: impl Fn() + 'static) -> Rc<Monitor> {
        let root = PathBuf::from("/");
        let home = glib::home_dir();
        let mut watched = vec![(root.clone(), DiskMonitor::default())];
        if device(&home).is_some() && device(&home) != device(&root) {
            watched.push((home, DiskMonitor::default()));
        }
        let m = Rc::new(Monitor {
            notifications,
            on_free_up: Rc::new(on_free_up),
            watched: RefCell::new(watched),
            last: Cell::new(0),
        });
        m.check();
        let weak = Rc::downgrade(&m);
        glib::timeout_add_local(EVERY, move || match weak.upgrade() {
            Some(m) => {
                m.check();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        m
    }

    fn check(self: &Rc<Self>) {
        let mut low = false;
        for (path, monitor) in self.watched.borrow_mut().iter_mut() {
            let (free, total) = stat(path);
            // An unreadable filesystem says nothing.
            if total == 0 {
                continue;
            }
            low |= monitor.update(free, total).is_some();
        }
        if low {
            self.post();
        }
    }

    fn post(self: &Rc<Self>) {
        let on_free_up = self.on_free_up.clone();
        let id = self.notifications.notify_own(
            Incoming {
                app_name: "Plutos".to_owned(),
                summary: DISK_COPY.to_owned(),
                body: String::new(),
                actions: vec![(FREE_KEY.to_owned(), DISK_ACTION.to_owned())],
                expire_timeout: -1,
                replaces_id: self.last.get(),
                desktop_entry: None,
                critical: false,
            },
            move |action| {
                if action == FREE_KEY {
                    on_free_up();
                }
            },
        );
        self.last.set(id);
    }
}
