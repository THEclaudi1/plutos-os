//! The copy and configure stages: unpack the image into the mounted target
//! (resumable, in MB), then make it this computer's system: fstab and crypttab
//! by UUID, names, locale, the account, network connections, snapper, the
//! initramfs and the first-run markers.
//!
//! Hard rules, pinned by tests:
//! - the account password reaches `chpasswd` on stdin only, never argv, the
//!   environment or a file, and never appears in a log line;
//! - the account is made here, by Pikko, never by a Calamares job (R11);
//! - Wi-Fi secrets are copied by `install` as the files NetworkManager
//!   already keeps (root-owned, 0600); this process never reads them;
//! - nothing is ever copied over `/`.

mod account;
mod configure;
mod copy;

pub use account::{create_account, valid_login};
pub use configure::{Configure, FIRST_RUN_MARKER, SNAPUP_MARKER};
pub(crate) use configure::{Mount, parse_mounts};
pub use copy::{CopySystem, Entry, parse_listing, plan_chunks};

use crate::stages::StageError;
use pikko_os_core::Runner;
use std::path::{Component, Path};
use std::process::Output;

pub(crate) fn fail(msg: impl Into<String>) -> StageError {
    StageError::Failed(msg.into())
}

/// Start a program and require success. Never echoes stdin.
pub(crate) fn run_ok(
    r: &dyn Runner,
    argv: &[&str],
    stdin: Option<&[u8]>,
) -> Result<Output, StageError> {
    let res = match stdin {
        Some(s) => r.run_with_stdin(argv, s),
        None => r.run(argv),
    };
    let o = res.map_err(|e| fail(format!("{} could not start: {e}", argv[0])))?;
    if o.status.success() {
        return Ok(o);
    }
    let err = String::from_utf8_lossy(&o.stderr);
    let err: String = err.trim().chars().take(300).collect();
    Err(fail(format!("{} failed ({}): {err}", argv[0], o.status)))
}

/// The target must be a real folder below `/`, never `/` itself.
pub(crate) fn check_target(target: &Path) -> Result<(), StageError> {
    if !target.is_absolute()
        || target.components().count() < 2
        || target.components().any(|c| c == Component::ParentDir)
    {
        return Err(fail(
            "the target folder must be an absolute folder below /, never / itself",
        ));
    }
    Ok(())
}
