//! Test tool for os/docker/convert-tests/t_crash.sh (never packaged; built only
//! with `--features fault-injection`). Runs the Converted profile against a
//! throwaway root directory with the real tools.
//!   convert-crash-harness apply ROOT   (honours PIKKO_CONVERT_FAIL_AT)
//!   convert-crash-harness undo ROOT

use pikko_os_core::*;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [cmd, root] = a.as_slice() else {
        eprintln!("usage: convert-crash-harness apply|undo ROOT");
        std::process::exit(2);
    };
    let target = Target::root_from_command_line(root).expect("a usable root");
    let progress = |p: Progress| eprintln!("[{}/{}] {}", p.done, p.total, p.words);
    let ex = Executor {
        runner: &SystemRunner,
        journal_path: journal_path_for(&target),
        target,
        progress: &progress,
    };
    let r = match cmd.as_str() {
        "apply" => {
            let facts = facts_from_root(Path::new(root), &SystemRunner).expect("facts");
            ex.apply_as(Profile::Converted, plan(Profile::Converted, &facts))
        }
        "undo" => ex.undo(),
        _ => {
            eprintln!("usage: convert-crash-harness apply|undo ROOT");
            std::process::exit(2);
        }
    };
    if let Err(e) = r {
        eprintln!("harness: {e}");
        std::process::exit(1);
    }
}
