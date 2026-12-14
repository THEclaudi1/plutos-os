//! The greetd client against a scripted fake greetd on a temp UnixListener.
#![cfg(target_os = "linux")]

use std::io::ErrorKind;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::thread::{self, JoinHandle};

use greetd_ipc::codec::SyncCodec;
use greetd_ipc::{AuthMessageType, ErrorType, Request, Response};
use pikko_auth::{GreetdClient, GreetdStep, MAX_SECRET_BYTES};
use secrecy::SecretString;
use serde_json::{Value, json};

struct Fake {
    path: PathBuf,
    thread: JoinHandle<Vec<Value>>,
}

/// Serves one connection: for each (expected request, reply) it reads a request,
/// asserts it matches, and replies. Returns every request seen after the script
/// until the client hangs up.
fn fake(script: Vec<(Value, Option<Response>)>) -> Fake {
    let path = std::env::temp_dir().join(format!(
        "pikko-greetd-test-{}-{}.sock",
        std::process::id(),
        std::thread::current()
            .name()
            .unwrap_or("t")
            .replace("::", "_")
    ));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    let p2 = path.clone();
    let thread = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        for (want, reply) in script {
            let got = Request::read_from(&mut s).expect("request");
            assert_eq!(serde_json::to_value(&got).unwrap(), want);
            if let Some(r) = reply {
                r.write_to(&mut s).unwrap();
            }
        }
        let mut rest = vec![];
        while let Ok(r) = Request::read_from(&mut s) {
            rest.push(serde_json::to_value(&r).unwrap());
        }
        let _ = std::fs::remove_file(&p2);
        rest
    });
    Fake { path, thread }
}

fn prompt(text: &str) -> Response {
    Response::AuthMessage {
        auth_message_type: AuthMessageType::Secret,
        auth_message: text.into(),
    }
}

fn create(user: &str) -> Value {
    json!({"type": "create_session", "username": user})
}

fn post(r: Option<&str>) -> Value {
    json!({"type": "post_auth_message_response", "response": r})
}

fn secret(s: &str) -> SecretString {
    SecretString::from(s.to_owned())
}

#[test]
fn wrong_password_returns_error_then_new_session_possible() {
    let f = fake(vec![
        (create("alice"), Some(prompt("Password:"))),
        (
            post(Some("bad")),
            Some(Response::Error {
                error_type: ErrorType::AuthError,
                description: "Authentication failed".into(),
            }),
        ),
        (create("alice"), Some(prompt("Password:"))),
        (post(Some("good")), Some(Response::Success)),
    ]);
    let mut c = GreetdClient::connect(&f.path).unwrap();
    assert_eq!(
        c.create_session("alice").unwrap(),
        GreetdStep::Secret {
            prompt: "Password:".into(),
            echo: false
        }
    );
    assert_eq!(
        c.answer(Some(secret("bad"))).unwrap(),
        GreetdStep::Error("Authentication failed".into())
    );
    assert_eq!(
        c.create_session("alice").unwrap(),
        GreetdStep::Secret {
            prompt: "Password:".into(),
            echo: false
        }
    );
    assert_eq!(
        c.answer(Some(secret("good"))).unwrap(),
        GreetdStep::Authenticated
    );
    drop(c);
    // The error ended the first session (greetd does that itself, so no cancel
    // was sent for it); the second was authenticated but never started, so only
    // that one is cancelled on drop.
    assert_eq!(
        f.thread.join().unwrap(),
        vec![json!({"type": "cancel_session"})]
    );
}

#[test]
fn secret_prompt_then_authenticated_then_start_sends_exact_cmd() {
    let f = fake(vec![
        (
            create("bob"),
            Some(Response::AuthMessage {
                auth_message_type: AuthMessageType::Visible,
                auth_message: "Name:".into(),
            }),
        ),
        (post(Some("bob2")), Some(prompt("Password:"))),
        (
            post(Some("pw")),
            Some(Response::AuthMessage {
                auth_message_type: AuthMessageType::Info,
                auth_message: "Welcome".into(),
            }),
        ),
        (post(None), Some(Response::Success)),
        (
            json!({"type": "start_session", "cmd": ["/usr/bin/pikko-session"], "env": ["XDG_SESSION_TYPE=wayland"]}),
            Some(Response::Success),
        ),
    ]);
    let mut c = GreetdClient::connect(&f.path).unwrap();
    assert_eq!(
        c.create_session("bob").unwrap(),
        GreetdStep::Secret {
            prompt: "Name:".into(),
            echo: true
        }
    );
    assert_eq!(
        c.answer(Some(secret("bob2"))).unwrap(),
        GreetdStep::Secret {
            prompt: "Password:".into(),
            echo: false
        }
    );
    assert_eq!(
        c.answer(Some(secret("pw"))).unwrap(),
        GreetdStep::Info("Welcome".into())
    );
    assert_eq!(c.answer(None).unwrap(), GreetdStep::Authenticated);
    c.start(&["/usr/bin/pikko-session"], &["XDG_SESSION_TYPE=wayland"])
        .unwrap();
    drop(c);
    // Started: no cancel on drop.
    assert!(f.thread.join().unwrap().is_empty());
}

#[test]
fn cancel_session_sent_on_drop_mid_auth() {
    let f = fake(vec![(create("carol"), Some(prompt("Password:")))]);
    let mut c = GreetdClient::connect(&f.path).unwrap();
    c.create_session("carol").unwrap();
    drop(c);
    assert_eq!(
        f.thread.join().unwrap(),
        vec![json!({"type": "cancel_session"})]
    );
}

#[test]
fn explicit_cancel_is_sent_once() {
    let f = fake(vec![
        (create("dave"), Some(prompt("Password:"))),
        (json!({"type": "cancel_session"}), Some(Response::Success)),
    ]);
    let mut c = GreetdClient::connect(&f.path).unwrap();
    c.create_session("dave").unwrap();
    c.cancel().unwrap();
    c.cancel().unwrap();
    drop(c);
    assert!(f.thread.join().unwrap().is_empty());
}

#[test]
fn debug_output_never_shows_the_secret() {
    let word = "hunter2-fixture-value";
    let f = fake(vec![
        (create("erin"), Some(prompt("Password:"))),
        (
            post(Some(word)),
            Some(Response::Error {
                error_type: ErrorType::AuthError,
                description: "Authentication failed".into(),
            }),
        ),
    ]);
    let mut c = GreetdClient::connect(&f.path).unwrap();
    c.create_session("erin").unwrap();
    let s = secret(word);
    let step = c.answer(Some(s.clone())).unwrap();
    let too_long = c.answer(Some(secret(&"q".repeat(600)))).unwrap_err();
    let all = format!("{s:?} {step:?} {c:?} {too_long:?} {too_long}");
    assert!(!all.contains(word), "{all}");
    assert!(!all.contains("qqqq"), "{all}");
    drop(c);
    f.thread.join().unwrap();
}

#[test]
fn connect_from_env_missing_is_error() {
    // Only this test touches the environment in this test binary.
    unsafe { std::env::remove_var("GREETD_SOCK") };
    assert_eq!(
        GreetdClient::connect_from_env().unwrap_err().kind(),
        ErrorKind::NotFound
    );
    unsafe { std::env::set_var("GREETD_SOCK", "/nonexistent/pikko-greetd-test.sock") };
    assert!(GreetdClient::connect_from_env().is_err());
    unsafe { std::env::remove_var("GREETD_SOCK") };
}

#[test]
fn oversized_secret_refused_before_sending() {
    let f = fake(vec![(create("frank"), Some(prompt("Password:")))]);
    let mut c = GreetdClient::connect(&f.path).unwrap();
    c.create_session("frank").unwrap();
    let e = c
        .answer(Some(secret(&"x".repeat(MAX_SECRET_BYTES + 1))))
        .unwrap_err();
    assert_eq!(e.kind(), ErrorKind::InvalidInput);
    // Exactly 511 bytes is allowed on the wire; 512 never is. Nothing was sent
    // for the long one: the next thing greetd sees is the cancel on drop.
    drop(c);
    assert_eq!(
        f.thread.join().unwrap(),
        vec![json!({"type": "cancel_session"})]
    );
}
