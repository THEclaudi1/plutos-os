//! `RealHelper` against a fake helper on a unix socket that speaks polkit's
//! helper protocol (the real, socket-activated helper cannot run in Docker).
#![cfg(target_os = "linux")]
mod common;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::mpsc;

use common::*;
use pikko_polkit::{HelperResult, HelperRunner, PromptRequest, RealHelper};

/// What the fake helper saw on the wire, line by line.
struct Fake {
    path: PathBuf,
    seen: mpsc::Receiver<Vec<String>>,
}

/// Serves one connection: reads user and cookie, sends `script` lines, and
/// after each `PAM_PROMPT_ECHO_OFF` reads one answer line.
fn fake_helper(script: &'static [&'static str], expect_answers: usize) -> Fake {
    let path = std::env::temp_dir().join(uniq("pikko-polkit-helper"));
    let listener = UnixListener::bind(&path).expect("bind");
    let (tx, seen) = mpsc::channel();
    std::thread::spawn(move || {
        let (s, _) = listener.accept().expect("accept");
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut w = s;
        let mut lines = Vec::new();
        let mut line = String::new();
        for _ in 0..2 {
            line.clear();
            r.read_line(&mut line).unwrap();
            lines.push(line.trim_end().to_owned());
        }
        let mut answers = 0;
        for l in script {
            if writeln!(w, "{l}").is_err() {
                break; // the client hung up (it refused to send)
            }
            if l.starts_with("PAM_PROMPT_ECHO_OFF") && answers < expect_answers {
                line.clear();
                if r.read_line(&mut line).unwrap() > 0 {
                    lines.push(line.trim_end().to_owned());
                }
                answers += 1;
            }
        }
        let _ = tx.send(lines);
    });
    Fake { path, seen }
}

fn req() -> PromptRequest {
    PromptRequest {
        action_id: "a".into(),
        message: "m".into(),
        icon_name: String::new(),
        caller_pid: None,
        details: Default::default(),
    }
}

fn run(fake: &Fake, answers: Vec<pikko_polkit::PromptAnswer>) -> HelperResult {
    let ui = TestUi::new(answers);
    block_on(RealHelper::with_socket(&fake.path).verify(
        my_uid(),
        "cookie-for-fake",
        ui.as_ref(),
        &req(),
    ))
}

fn my_name() -> String {
    nix::unistd::User::from_uid(nix::unistd::getuid())
        .unwrap()
        .unwrap()
        .name
}

#[test]
fn sends_user_cookie_and_password_and_reports_success() {
    let secret = random_secret();
    let fake = fake_helper(
        &[
            "PAM_TEXT_INFO hello",
            "PAM_PROMPT_ECHO_OFF Password: ",
            "SUCCESS",
        ],
        1,
    );
    assert_eq!(run(&fake, vec![pw(&secret)]), HelperResult::Authenticated);
    let seen = fake.seen.recv().unwrap();
    assert_eq!(seen, vec![my_name(), "cookie-for-fake".to_owned(), secret]);
}

#[test]
fn failure_line_is_failed() {
    let fake = fake_helper(
        &[
            "PAM_PROMPT_ECHO_OFF Password: ",
            "PAM_ERROR_MSG Authentication failure",
            "FAILURE",
        ],
        1,
    );
    assert_eq!(run(&fake, vec![pw("whatever")]), HelperResult::Failed);
}

#[test]
fn cancel_answer_is_cancelled_and_sends_nothing() {
    let fake = fake_helper(&["PAM_PROMPT_ECHO_OFF Password: "], 1);
    assert_eq!(
        run(&fake, vec![pikko_polkit::PromptAnswer::Cancel]),
        HelperResult::Cancelled
    );
    assert_eq!(
        fake.seen.recv().unwrap().len(),
        2,
        "only user and cookie were sent"
    );
}

#[test]
fn oversized_secret_is_failed_and_never_sent() {
    let fake = fake_helper(&["PAM_PROMPT_ECHO_OFF Password: ", "SUCCESS"], 1);
    let long = "x".repeat(512);
    assert_eq!(run(&fake, vec![pw(&long)]), HelperResult::Failed);
    assert_eq!(fake.seen.recv().unwrap().len(), 2, "no part of it was sent");
}

#[test]
fn secret_of_exactly_511_bytes_is_sent_whole() {
    let fake = fake_helper(&["PAM_PROMPT_ECHO_OFF Password: ", "SUCCESS"], 1);
    let max = "y".repeat(511);
    assert_eq!(run(&fake, vec![pw(&max)]), HelperResult::Authenticated);
    assert_eq!(fake.seen.recv().unwrap()[2], max);
}

#[test]
fn line_break_in_secret_is_failed_and_never_sent() {
    let fake = fake_helper(&["PAM_PROMPT_ECHO_OFF Password: "], 1);
    assert_eq!(run(&fake, vec![pw("two\nlines")]), HelperResult::Failed);
    assert_eq!(fake.seen.recv().unwrap().len(), 2);
}

#[test]
fn missing_socket_is_failed() {
    let ui = TestUi::new(vec![]);
    let gone = std::env::temp_dir().join(uniq("pikko-polkit-nothing"));
    let r = block_on(RealHelper::with_socket(gone).verify(my_uid(), "c", ui.as_ref(), &req()));
    assert_eq!(r, HelperResult::Failed);
    assert!(ui.asks().is_empty());
}
