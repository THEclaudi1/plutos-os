//! `/usr/libexec/pikko/pikko-convert-helper`: see `pikko_convert::helper`.
//! Fixed subcommands only; polkit's `org.pikkoos.convert` names this file.

use pikko_convert::helper::{HelperEnv, run};
use pikko_convert::{PROGRESS_PATH, now_unix, running_as_root};
use pikko_os_core::{SystemRunner, Target};
use std::path::PathBuf;

/// Test builds only (`test-hooks`): act on `/` through the offline forms of the
/// tools, for Docker tests where systemd is not PID 1.
#[cfg(feature = "test-hooks")]
fn target() -> Target {
    if std::env::var("PIKKO_CONVERT_OFFLINE").as_deref() == Ok("1") {
        return Target::root("/").expect("/ is a usable root");
    }
    Target::Host
}

#[cfg(not(feature = "test-hooks"))]
fn target() -> Target {
    Target::Host
}

fn main() {
    let Ok(args) = std::env::args_os()
        .skip(1)
        .map(|a| a.into_string())
        .collect::<Result<Vec<_>, _>>()
    else {
        eprintln!("usage: pikko-convert-helper apply|undo|status [--json]|remove-gnome");
        std::process::exit(2);
    };
    let env = HelperEnv {
        runner: &SystemRunner,
        target: target(),
        is_root: running_as_root(),
        now_unix: now_unix(),
        progress_path: PathBuf::from(PROGRESS_PATH),
    };
    let code = run(&args, &env, &mut std::io::stdout(), &mut std::io::stderr());
    std::process::exit(code);
}
