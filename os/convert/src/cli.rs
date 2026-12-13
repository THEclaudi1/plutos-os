//! `/usr/bin/pikko-convert`.
//!   pikko-convert                  the guided app (`pikko-app convert`)
//!   pikko-convert --undo           go back; asks for the password through polkit
//!   pikko-convert --status [--json]

use crate::helper_argv;
use crate::launcher::Launcher;
use crate::status::{self, load_status};
use std::io::Write;
use std::path::PathBuf;

/// The guided app's entry point: the `convert` app of the `pikko-app` host
/// (`pikko-apps`), whose backend is `ui_backend`.
const GUIDED_APP: &[&str] = &["pikko-app", "convert"];

pub struct CliEnv<'a> {
    pub launcher: &'a dyn Launcher,
    pub is_root: bool,
    pub journal_path: PathBuf,
    pub now_unix: u64,
}

fn say(w: &mut dyn Write, text: &str) {
    let _ = writeln!(w, "{text}");
}

pub fn run(args: &[String], env: &CliEnv, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        [] => start_app(env, err),
        ["--undo"] => {
            let argv = helper_argv("undo", env.is_root);
            let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
            match env.launcher.run_inherit(&refs) {
                Ok(code) => code,
                Err(e) => {
                    say(err, &format!("Plutos could not start the undo: {e}"));
                    1
                }
            }
        }
        ["--status"] => status_cmd(env, false, out, err),
        ["--status", "--json"] => status_cmd(env, true, out, err),
        ["--help"] | ["-h"] => {
            say(out, USAGE);
            0
        }
        _ => {
            say(err, USAGE);
            2
        }
    }
}

const USAGE: &str = "usage: pikko-convert [--undo | --status [--json]]";

fn start_app(env: &CliEnv, err: &mut dyn Write) -> i32 {
    match env.launcher.run_inherit(GUIDED_APP) {
        Ok(code) => code,
        Err(_) => {
            say(
                err,
                "The Plutos app is not installed here yet. You can still check where things \
                 stand with pikko-convert --status, or go back with sudo pikko-convert --undo.",
            );
            1
        }
    }
}

fn status_cmd(env: &CliEnv, json: bool, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    match load_status(&env.journal_path, env.now_unix) {
        Ok(st) => {
            if json {
                say(out, &serde_json::to_string_pretty(&st).unwrap_or_default());
            } else {
                say(out, &status::words(&st));
            }
            0
        }
        Err(e) => {
            say(
                err,
                &format!("The conversion record could not be read: {e}"),
            );
            1
        }
    }
}
