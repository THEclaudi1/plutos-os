//! Test driver: starts the helper the way agentd does (a child with a socket
//! pair, through `RemoteHelper`), sends each request in order, prints each
//! response as one JSON line, then closes the pair.
//!
//!   cargo run -p pikko-input-helper --example drive -- [--fake-guard FILE] REQUEST_JSON...
//!   cargo run -p pikko-input-helper --example drive -- [--fake-guard FILE] pap-dump [SCOPE [WAIT_MS]]
//!
//! `pap-dump` sends one `PapRead` (a snapshot; SCOPE is `focused`, `all`,
//! the default, or `app:<app id>`) and prints each frame of the answer as
//! one line of `pap_schema::frame_to_json`, its string refs resolved
//! through the answer's own string table. With WAIT_MS the helper is
//! started first (a `PapConfig`) and the read waits that long (so apps can
//! reach the helper's PAP socket meanwhile, `t_pap_interim.sh`).
//!
//! Needs the helper binary built (`cargo build -p pikko-input-helper`), found
//! beside this example's folder, or at `$PIKKO_INPUT_HELPER`.

use std::path::PathBuf;

use pikko_agent::computer::helper_protocol::handle;
use pikko_agent::computer::pap::{PapRead, PapScope, PapUpdate};
use pikko_agent::computer::{ChildLauncher, InputHelper, RemoteHelper, Request};

fn helper_binary() -> Result<PathBuf, String> {
    if let Some(p) = std::env::var_os("PIKKO_INPUT_HELPER") {
        return Ok(p.into());
    }
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    // target/<profile>/examples/drive -> target/<profile>/pikko-input-helper
    let beside = me
        .parent()
        .and_then(|d| d.parent())
        .map(|d| d.join("pikko-input-helper"));
    match beside {
        Some(p) if p.exists() => Ok(p),
        _ => Err("Build the helper first: cargo build -p pikko-input-helper".into()),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut helper_args = vec!["--fd".to_string(), "3".to_string()];
    if args.first().map(String::as_str) == Some("--fake-guard") {
        if args.len() < 2 {
            eprintln!("--fake-guard needs a file");
            return std::process::ExitCode::from(2);
        }
        helper_args.push(args.remove(0));
        helper_args.push(args.remove(0));
    }
    let pap_dump = args.first().map(String::as_str) == Some("pap-dump");
    let wait = match args.get(2).filter(|_| pap_dump).map(|w| w.parse::<u64>()) {
        Some(Ok(ms)) => Some(ms),
        None => None,
        Some(Err(_)) => {
            eprintln!("pap-dump's wait is a number of ms");
            return std::process::ExitCode::from(2);
        }
    };
    let dump = match args.first().map(String::as_str) {
        Some("pap-dump") => match scope(args.get(1).map(String::as_str)) {
            Some(s) if args.len() <= 3 => Some(s),
            _ => {
                eprintln!("pap-dump takes one scope: focused, all or app:<app id>");
                return std::process::ExitCode::from(2);
            }
        },
        _ => None,
    };
    let mut requests = Vec::new();
    for text in args.iter().filter(|_| dump.is_none()) {
        match serde_json::from_str::<Request>(text) {
            Ok(r) => requests.push(r),
            Err(e) => {
                eprintln!("Not a request: {text} ({e})");
                return std::process::ExitCode::from(2);
            }
        }
    }
    let program = match helper_binary() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return std::process::ExitCode::from(2);
        }
    };
    let remote = RemoteHelper::new(Box::new(ChildLauncher::new(program).with_args(helper_args)));
    if let Some(scope) = dump {
        if let Some(ms) = wait {
            if let Err(e) = remote.pap_config(Default::default()).await {
                eprintln!("The helper didn't start: {e}");
                return std::process::ExitCode::from(1);
            }
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
        }
        let read = PapRead {
            since: None,
            scope,
            shape: pap_tree::Shape::default(),
        };
        return match remote.pap_read(read).await {
            Ok(update) => print_frames(&update),
            Err(e) => {
                eprintln!("The helper couldn't read the trees: {e}");
                std::process::ExitCode::from(1)
            }
        };
    }
    for request in requests {
        let response = handle(&remote, request).await;
        match serde_json::to_string(&response) {
            Ok(line) => println!("{line}"),
            Err(e) => {
                eprintln!("Couldn't print an answer: {e}");
                return std::process::ExitCode::from(1);
            }
        }
    }
    // Dropping the helper closes the pair; the child exits.
    drop(remote);
    std::process::ExitCode::SUCCESS
}

fn scope(arg: Option<&str>) -> Option<PapScope> {
    match arg {
        None | Some("all") => Some(PapScope::All),
        Some("focused") => Some(PapScope::Focused),
        Some(a) => a
            .strip_prefix("app:")
            .filter(|id| !id.is_empty())
            .map(|id| PapScope::App(id.to_string())),
    }
}

/// Each frame as one JSON line. The answer is self-contained: its table
/// starts empty and each frame's new strings are added as it is read.
fn print_frames(update: &PapUpdate) -> std::process::ExitCode {
    use pap_schema::{Body, StringTable, decode_frame, frame_to_json};
    let mut strings = StringTable::default();
    for bytes in &update.frames {
        let frame = match decode_frame(bytes, usize::MAX) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("The helper sent a frame I can't read: {e}");
                return std::process::ExitCode::from(1);
            }
        };
        let new = match &frame.body {
            Body::Snapshot(s) => s.new_strings.as_slice(),
            Body::Diff(d) => d.new_strings.as_slice(),
            _ => &[],
        };
        if let Err(e) = strings.extend(new) {
            eprintln!("The helper sent strings I can't read: {e}");
            return std::process::ExitCode::from(1);
        }
        println!("{}", frame_to_json(&frame, &strings));
    }
    std::process::ExitCode::SUCCESS
}
