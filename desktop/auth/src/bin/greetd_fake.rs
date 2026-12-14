//! A fake greetd for the test rig (feature `fake`, never packaged).
//!
//! Serves `GREETD_SOCK`. `CreateSession` asks one secret question; an answer
//! is accepted only if it equals the contents of `/etc/pikko-test/passphrase`
//! (`GREETD_FAKE_PASSPHRASE` names another file); `StartSession` after that
//! is accepted. Each request is recorded, one line each, to the file named by
//! `GREETD_FAKE_LOG` (default `$GREETD_SOCK.log`):
//!
//!   CREATE <user>
//!   ANSWER                  (an answer reached greetd; its text is never recorded)
//!   AUTH_FAILED             (the answer was wrong)
//!   CANCEL                  (CancelSession, or greetd's own cancel after a failure)
//!   START <cmd json> <env json>
//!
//! One client at a time; a client that hangs up mid-session is a `CANCEL`.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;

use greetd_ipc::codec::SyncCodec;
use greetd_ipc::{AuthMessageType, ErrorType, Request, Response};

const PASSPHRASE: &str = "/etc/pikko-test/passphrase";

fn main() {
    let Some(sock) = std::env::var_os("GREETD_SOCK").map(PathBuf::from) else {
        eprintln!("greetd_fake: GREETD_SOCK is not set");
        std::process::exit(2);
    };
    let log_path = std::env::var_os("GREETD_FAKE_LOG")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let mut p = sock.clone().into_os_string();
            p.push(".log");
            PathBuf::from(p)
        });
    let pass_path = std::env::var_os("GREETD_FAKE_PASSPHRASE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(PASSPHRASE));
    let _ = fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).unwrap_or_else(|e| {
        eprintln!("greetd_fake: {}: {e}", sock.display());
        std::process::exit(1);
    });
    let log = |line: &str| {
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&log_path) {
            let _ = writeln!(f, "{line}");
        }
    };
    // Tests wait for this line before they start the greeter.
    log("READY");
    for conn in listener.incoming() {
        let Ok(mut s) = conn else { continue };
        let mut open = false;
        let mut authenticated = false;
        while let Ok(req) = Request::read_from(&mut s) {
            let reply = match req {
                Request::CreateSession { username } => {
                    log(&format!("CREATE {username}"));
                    open = true;
                    authenticated = false;
                    Response::AuthMessage {
                        auth_message_type: AuthMessageType::Secret,
                        auth_message: "Password: ".into(),
                    }
                }
                Request::PostAuthMessageResponse { response } => {
                    if response.is_some() {
                        log("ANSWER");
                    }
                    // A slow check (the rig's `slow` marker, as the PAM script).
                    if std::path::Path::new("/etc/pikko-test/slow").exists() {
                        std::thread::sleep(std::time::Duration::from_secs(3));
                    }
                    let want = fs::read(&pass_path).unwrap_or_default();
                    let ok = open
                        && !want.is_empty()
                        && response.as_deref().map(str::as_bytes) == Some(want.as_slice());
                    if ok {
                        authenticated = true;
                        Response::Success
                    } else {
                        log("AUTH_FAILED");
                        log("CANCEL");
                        open = false;
                        Response::Error {
                            error_type: ErrorType::AuthError,
                            description: "Authentication failed".into(),
                        }
                    }
                }
                Request::StartSession { cmd, env } => {
                    if authenticated {
                        log(&format!(
                            "START {} {}",
                            serde_json::to_string(&cmd).unwrap_or_default(),
                            serde_json::to_string(&env).unwrap_or_default()
                        ));
                        open = false;
                        authenticated = false;
                        Response::Success
                    } else {
                        Response::Error {
                            error_type: ErrorType::Error,
                            description: "not authenticated".into(),
                        }
                    }
                }
                Request::CancelSession => {
                    log("CANCEL");
                    open = false;
                    authenticated = false;
                    Response::Success
                }
            };
            if reply.write_to(&mut s).is_err() {
                break;
            }
        }
        if open {
            log("CANCEL");
        }
    }
}
