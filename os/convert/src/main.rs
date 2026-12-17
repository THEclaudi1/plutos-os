//! `/usr/bin/pikko-convert`: see `pikko_convert::cli`.

use pikko_convert::cli::{CliEnv, run};
use pikko_convert::launcher::SystemLauncher;
use pikko_convert::{now_unix, running_as_root};
use pikko_os_core::JOURNAL_PATH;
use std::path::PathBuf;

fn main() {
    let Ok(args) = std::env::args_os()
        .skip(1)
        .map(|a| a.into_string())
        .collect::<Result<Vec<_>, _>>()
    else {
        eprintln!("usage: pikko-convert [--undo | --status [--json]]");
        std::process::exit(2);
    };
    let env = CliEnv {
        launcher: &SystemLauncher,
        is_root: running_as_root(),
        journal_path: PathBuf::from(JOURNAL_PATH),
        now_unix: now_unix(),
    };
    let code = run(&args, &env, &mut std::io::stdout(), &mut std::io::stderr());
    std::process::exit(code);
}
