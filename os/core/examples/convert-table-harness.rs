//! Test tool for os/docker/convert-tests/t_table.sh (never packaged). Runs the
//! Converted profile against `Target::Root("/")`, the offline forms of every tool,
//! inside the throwaway pikko-ubuntu-desktop container (Docker has no systemd as
//! PID 1, so there is no online systemctl). It refuses to run outside such a
//! container: the marker file is written by ubuntu-desktop.Dockerfile.
//!   convert-table-harness apply
//!   convert-table-harness undo

use pikko_os_core::*;
use std::path::Path;

const MARKER: &str = "/etc/pikko-test-container";

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [cmd] = a.as_slice() else {
        eprintln!("usage: convert-table-harness apply|undo");
        std::process::exit(2);
    };
    if !Path::new(MARKER).is_file() {
        eprintln!("harness: {MARKER} is missing; this runs only inside the test container");
        std::process::exit(2);
    }
    let target = Target::root("/").expect("a usable root");
    let progress = |p: Progress| eprintln!("[{}/{}] {}", p.done, p.total, p.words);
    let ex = Executor {
        runner: &SystemRunner,
        journal_path: journal_path_for(&target),
        target,
        progress: &progress,
    };
    let r = match cmd.as_str() {
        "apply" => {
            let facts = facts_from_root(Path::new("/"), &SystemRunner).expect("facts");
            ex.apply_as(Profile::Converted, plan(Profile::Converted, &facts))
        }
        "undo" => ex.undo(),
        _ => {
            eprintln!("usage: convert-table-harness apply|undo");
            std::process::exit(2);
        }
    };
    if let Err(e) = r {
        eprintln!("harness: {e}");
        std::process::exit(1);
    }
}
