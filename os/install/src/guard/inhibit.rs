//! Keep the computer awake while installing: a logind inhibitor lock on
//! sleep, idle and the lid switch, in "block" mode, held for the whole run.
//!
//! The lock is taken by `systemd-inhibit`, which calls logind's
//! `Inhibit("sleep:idle:handle-lid-switch", who, why, "block")` and then runs a
//! fixed `sleep infinity` that keeps the lock's descriptor open. Dropping the
//! [`Inhibit`] ends that process, which releases the lock.

use std::io;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// The `what` string handed to logind.
pub const INHIBIT_WHAT: &str = "sleep:idle:handle-lid-switch";

/// The one fixed argv. Nothing in it comes from a caller.
pub fn inhibit_argv() -> Vec<String> {
    [
        "systemd-inhibit",
        &format!("--what={INHIBIT_WHAT}"),
        "--who=Plutos OS installer",
        "--why=Installing Plutos OS",
        "--mode=block",
        "sleep",
        "infinity",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

pub struct Inhibit {
    child: Child,
}

impl Inhibit {
    /// Take the lock. Fails when the helper cannot start or ends at once (no
    /// logind to talk to), so a missing lock is never silent.
    pub fn acquire() -> io::Result<Inhibit> {
        let argv = inhibit_argv();
        let mut child = Command::new(&argv[0])
            .args(&argv[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        std::thread::sleep(Duration::from_millis(400));
        if let Some(status) = child.try_wait()? {
            return Err(io::Error::other(format!(
                "the sleep lock could not be taken ({status})"
            )));
        }
        Ok(Inhibit { child })
    }

    /// Still holding the lock?
    pub fn held(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Inhibit {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
