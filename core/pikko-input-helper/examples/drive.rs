//! Test driver: starts the helper the way agentd does (a child with a socket
//! pair, through `RemoteHelper`), sends each request in order, prints each
//! response as one JSON line, then closes the pair.
//!
//!   cargo run -p pikko-input-helper --example drive -- [--fake-guard FILE] REQUEST_JSON...
//!
//! Needs the helper binary built (`cargo build -p pikko-input-helper`), found
//! beside this example's folder, or at `$PIKKO_INPUT_HELPER`.

use std::path::PathBuf;

use pikko_agent::computer::helper_protocol::handle;
use pikko_agent::computer::{ChildLauncher, RemoteHelper, Request};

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
    let mut requests = Vec::new();
    for text in &args {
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
