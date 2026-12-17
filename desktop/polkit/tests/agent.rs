#![cfg(target_os = "linux")]
mod common;

use std::sync::Arc;

use common::*;
use futures_util::future::{join, join3, join4};
use pikko_polkit::{PromptAnswer, RETRY_NOTE, pick_identity};
use zbus::OwnedVariant as OwnedValue;
use zbus::Variant as Value;

const CANCELLED: &str = "org.freedesktop.PolicyKit1.Error.Cancelled";
const DENIED: &str = "org.freedesktop.DBus.Error.AccessDenied";

#[test]
fn registers_unix_session_subject_and_object_path() {
    block_on(async {
        let secret = random_secret();
        let rig = start(my_uid(), TestUi::new(vec![]), FixtureHelper::new(&secret)).await;
        let want = format!(
            "CALL RegisterAuthenticationAgent kind=unix-session session-id={} locale=en_US.UTF-8 path={AGENT_PATH}",
            rig.session_id
        );
        assert!(
            log_has(&want),
            "no registration line, log:\n{}",
            calls_log()
        );
    });
}

#[test]
fn non_authority_caller_is_refused() {
    block_on(async {
        let secret = random_secret();
        let ui = TestUi::new(vec![pw(&secret)]);
        let rig = start(my_uid() + 1, ui.clone(), FixtureHelper::new(&secret)).await;
        let cookie = uniq("cookie");
        let err = begin(
            &rig.caller,
            &rig.agent_name(),
            &cookie,
            "Install?",
            vec![user_identity(my_uid())],
        )
        .await
        .expect_err("must be refused");
        assert_eq!(error_name(&err), DENIED);
        let err = cancel(&rig.caller, &rig.agent_name(), &cookie)
            .await
            .expect_err("cancel refused too");
        assert_eq!(error_name(&err), DENIED);
        assert!(ui.asks().is_empty(), "a refused call showed a prompt");
        assert!(!calls_log().contains(&cookie));
    });
}

#[test]
fn begin_authentication_asks_with_message_and_responds_before_returning() {
    block_on(async {
        let secret = random_secret();
        let ui = TestUi::new(vec![pw(&secret)]);
        let rig = start(my_uid(), ui.clone(), FixtureHelper::new(&secret)).await;
        let cookie = uniq("cookie");
        begin(
            &rig.caller,
            &rig.agent_name(),
            &cookie,
            "Change the clock?",
            vec![user_identity(my_uid())],
        )
        .await
        .expect("authenticated");
        // No waiting: the response must already be in the mock's log.
        let me = my_uid();
        let want = format!(
            "CALL AuthenticationAgentResponse2 uid={me} cookie={cookie} identity=unix-user:{me}"
        );
        assert!(
            calls_log().contains(&want),
            "response not seen at return, log:\n{}",
            calls_log()
        );
        let asks = ui.asks();
        assert_eq!(asks.len(), 1);
        let (req, note) = &asks[0];
        assert_eq!(req.message, "Change the clock?");
        assert_eq!(req.action_id, "org.pikkoos.test.action");
        assert_eq!(req.icon_name, "dialog-password");
        assert_eq!(req.caller_pid, Some(4242));
        assert_eq!(
            req.details.get("program").map(String::as_str),
            Some("pkexec")
        );
        assert_eq!(*note, None);
        assert!(ui.closes() >= 1, "the prompt was left open");
    });
}

#[test]
fn cancel_returns_cancelled_error_and_no_response() {
    block_on(async {
        let secret = random_secret();
        let ui = TestUi::new(vec![PromptAnswer::Cancel]);
        let rig = start(my_uid(), ui.clone(), FixtureHelper::new(&secret)).await;
        let cookie = uniq("cookie");
        let err = begin(
            &rig.caller,
            &rig.agent_name(),
            &cookie,
            "Do it?",
            vec![user_identity(my_uid())],
        )
        .await
        .expect_err("cancelled");
        assert_eq!(error_name(&err), CANCELLED);
        assert!(
            !calls_log().contains(&cookie),
            "a cancelled request was answered"
        );
        assert!(ui.closes() >= 1);
    });
}

#[test]
fn cancel_authentication_signal_closes_prompt() {
    block_on(async {
        let secret = random_secret();
        let ui = TestUi::new(vec![]); // never answered
        let rig = start(my_uid(), ui.clone(), FixtureHelper::new(&secret)).await;
        let cookie = uniq("cookie");
        let name = rig.agent_name();
        let call = begin(
            &rig.caller,
            &name,
            &cookie,
            "Slow one",
            vec![user_identity(my_uid())],
        );
        let driver = async {
            wait_until("the prompt to open", || ui.asks().len() == 1).await;
            assert_eq!(ui.closes(), 0);
            cancel(&rig.caller, &name, &cookie)
                .await
                .expect("cancel call");
        };
        let (result, ()) = join(call, driver).await;
        assert_eq!(error_name(&result.expect_err("cancelled")), CANCELLED);
        assert!(ui.closes() >= 1, "the prompt stayed open");
        assert!(!calls_log().contains(&cookie));
    });
}

#[test]
fn wrong_password_retries_then_cancels_after_three() {
    block_on(async {
        let secret = random_secret();
        let wrong = random_secret();
        let ui = TestUi::new(vec![pw(&wrong), pw(&wrong), pw(&wrong), pw(&secret)]);
        let rig = start(my_uid(), ui.clone(), FixtureHelper::new(&secret)).await;
        let cookie = uniq("cookie");
        let err = begin(
            &rig.caller,
            &rig.agent_name(),
            &cookie,
            "Do it?",
            vec![user_identity(my_uid())],
        )
        .await
        .expect_err("three wrong passwords");
        assert_eq!(error_name(&err), CANCELLED);
        let notes: Vec<Option<String>> = ui.asks().into_iter().map(|(_, n)| n).collect();
        assert_eq!(
            notes,
            vec![
                None,
                Some(RETRY_NOTE.to_owned()),
                Some(RETRY_NOTE.to_owned())
            ],
            "asked three times, the retries with the note"
        );
        assert_eq!(RETRY_NOTE, "That password didn't work.");
        assert!(!calls_log().contains(&cookie));
    });
}

#[test]
fn right_password_after_a_wrong_one_still_authenticates() {
    block_on(async {
        let secret = random_secret();
        let ui = TestUi::new(vec![pw(&random_secret()), pw(&secret)]);
        let rig = start(my_uid(), ui.clone(), FixtureHelper::new(&secret)).await;
        let cookie = uniq("cookie");
        begin(
            &rig.caller,
            &rig.agent_name(),
            &cookie,
            "Do it?",
            vec![user_identity(my_uid())],
        )
        .await
        .expect("second try works");
        assert!(calls_log().contains(&format!("cookie={cookie} ")));
        assert_eq!(ui.asks()[1].1.as_deref(), Some(RETRY_NOTE));
    });
}

#[test]
fn second_request_waits_for_first() {
    block_on(async {
        let secret = random_secret();
        let ui = TestUi::new(vec![]);
        let rig = start(my_uid(), ui.clone(), FixtureHelper::new(&secret)).await;
        let (c1, c2) = (uniq("cookie-first"), uniq("cookie-second"));
        let name = rig.agent_name();
        let first = begin(
            &rig.caller,
            &name,
            &c1,
            "first",
            vec![user_identity(my_uid())],
        );
        let second = async {
            wait_until("the first prompt", || ui.asks().len() == 1).await;
            begin(
                &rig.caller,
                &name,
                &c2,
                "second",
                vec![user_identity(my_uid())],
            )
            .await
        };
        let driver = async {
            wait_until("the first prompt", || ui.asks().len() == 1).await;
            pause(600).await;
            assert_eq!(
                ui.asks().len(),
                1,
                "the second request was shown while the first was open"
            );
            assert_eq!(ui.asks()[0].0.message, "first");
            ui.push(pw(&secret));
            wait_until("the second prompt", || ui.asks().len() == 2).await;
            assert_eq!(ui.asks()[1].0.message, "second");
            ui.push(pw(&secret));
        };
        let (r1, r2, ()) = join3(first, second, driver).await;
        r1.expect("first authenticated");
        r2.expect("second authenticated");
        let log = calls_log();
        let (a, b) = (
            log.find(&format!("cookie={c1} ")),
            log.find(&format!("cookie={c2} ")),
        );
        assert!(
            a.is_some() && b.is_some() && a < b,
            "responses out of order:\n{log}"
        );
    });
}

#[test]
fn a_cancelled_waiter_does_not_close_the_open_prompt_or_lose_the_turn() {
    block_on(async {
        let secret = random_secret();
        let ui = TestUi::new(vec![]);
        let rig = start(my_uid(), ui.clone(), FixtureHelper::new(&secret)).await;
        let (c1, c2, c3) = (uniq("cookie-a"), uniq("cookie-b"), uniq("cookie-c"));
        let name = rig.agent_name();
        let ids = || vec![user_identity(my_uid())];
        let a = begin(&rig.caller, &name, &c1, "a", ids());
        let b = async {
            wait_until("prompt a", || ui.asks().len() == 1).await;
            begin(&rig.caller, &name, &c2, "b", ids()).await
        };
        let c = async {
            wait_until("prompt a", || ui.asks().len() == 1).await;
            pause(300).await; // b queues first
            begin(&rig.caller, &name, &c3, "c", ids()).await
        };
        let driver = async {
            wait_until("prompt a", || ui.asks().len() == 1).await;
            pause(700).await; // b and c are both queued
            cancel(&rig.caller, &name, &c2).await.expect("cancel b");
            pause(300).await;
            assert_eq!(ui.closes(), 0, "cancelling a waiter closed the open prompt");
            ui.push(pw(&secret));
            wait_until("prompt c", || ui.asks().len() == 2).await;
            assert_eq!(
                ui.asks()[1].0.message,
                "c",
                "c must follow a, skipping the cancelled b"
            );
            ui.push(pw(&secret));
        };
        let (ra, rb, rc, ()) = join4(a, b, c, driver).await;
        ra.expect("a done");
        assert_eq!(error_name(&rb.expect_err("b cancelled")), CANCELLED);
        rc.expect("c done");
    });
}

fn user(uid: u32) -> (String, std::collections::HashMap<String, OwnedValue>) {
    (
        "unix-user".into(),
        [(
            "uid".to_owned(),
            OwnedValue::try_from(Value::U32(uid)).unwrap(),
        )]
        .into(),
    )
}
fn group(gid: u32) -> (String, std::collections::HashMap<String, OwnedValue>) {
    (
        "unix-group".into(),
        [(
            "gid".to_owned(),
            OwnedValue::try_from(Value::U32(gid)).unwrap(),
        )]
        .into(),
    )
}

#[test]
fn picks_current_uid_over_other_admin() {
    let ids = vec![group(27), user(0), user(1000), user(1001)];
    assert_eq!(
        pick_identity(&ids, 1001),
        Some(1001),
        "the current uid when listed"
    );
    assert_eq!(
        pick_identity(&ids, 4242),
        Some(0),
        "else the first unix-user"
    );
    assert_eq!(
        pick_identity(&[group(27), group(4)], 1000),
        None,
        "groups are skipped"
    );
    assert_eq!(pick_identity(&[], 1000), None);
}

#[test]
fn picks_current_uid_over_other_admin_on_the_wire() {
    block_on(async {
        let secret = random_secret();
        let helper = FixtureHelper::new(&secret);
        let ui = TestUi::new(vec![pw(&secret)]);
        let rig = start(my_uid(), ui, helper.clone()).await;
        let cookie = uniq("cookie");
        let me = my_uid();
        let ids = vec![group_identity(27), user_identity(me + 7), user_identity(me)];
        begin(&rig.caller, &rig.agent_name(), &cookie, "Do it?", ids)
            .await
            .expect("authenticated");
        assert_eq!(*helper.uids.lock().unwrap(), vec![me]);
        assert!(calls_log().contains(&format!("cookie={cookie} identity=unix-user:{me}")));
    });
}

#[test]
fn no_user_identity_is_a_failure_with_no_prompt() {
    block_on(async {
        let secret = random_secret();
        let ui = TestUi::new(vec![pw(&secret)]);
        let rig = start(my_uid(), ui.clone(), FixtureHelper::new(&secret)).await;
        let err = begin(
            &rig.caller,
            &rig.agent_name(),
            &uniq("cookie"),
            "x",
            vec![group_identity(27)],
        )
        .await
        .expect_err("no user");
        assert_eq!(error_name(&err), "org.freedesktop.PolicyKit1.Error.Failed");
        assert!(ui.asks().is_empty());
    });
}

#[test]
fn unregisters_on_handle_drop() {
    block_on(async {
        let secret = random_secret();
        let mut rig = start(my_uid(), TestUi::new(vec![]), FixtureHelper::new(&secret)).await;
        let want = format!(
            "CALL UnregisterAuthenticationAgent kind=unix-session session-id={} path={AGENT_PATH}",
            rig.session_id
        );
        assert!(!calls_log().contains(&want), "unregistered too early");
        drop(rig.handle.take());
        assert!(
            log_has(&want),
            "no unregister line after the drop, log:\n{}",
            calls_log()
        );
    });
}

#[test]
fn explicit_unregister_runs_once_and_waits() {
    block_on(async {
        let secret = random_secret();
        let mut rig = start(my_uid(), TestUi::new(vec![]), FixtureHelper::new(&secret)).await;
        rig.handle
            .take()
            .unwrap()
            .unregister()
            .await
            .expect("unregister");
        let want = format!(
            "CALL UnregisterAuthenticationAgent kind=unix-session session-id={} ",
            rig.session_id
        );
        assert_eq!(
            calls_log().matches(&want).count(),
            1,
            "log:\n{}",
            calls_log()
        );
        pause(300).await;
        assert_eq!(
            calls_log().matches(&want).count(),
            1,
            "the drop unregistered again"
        );
    });
}

#[test]
fn cookie_and_password_absent_from_logs() {
    block_on(async {
        let secret = random_secret();
        let wrong = random_secret();
        let ui = TestUi::new(vec![pw(&wrong), pw(&secret)]);
        let rig = start(my_uid(), ui, FixtureHelper::new(&secret)).await;
        let cookie = uniq("cookie-secretlike");
        begin(
            &rig.caller,
            &rig.agent_name(),
            &cookie,
            "Do it?",
            vec![user_identity(my_uid())],
        )
        .await
        .expect("authenticated");
        // A refused and a cancelled request too.
        let c2 = uniq("cookie-secretlike");
        let _ = begin(
            &rig.caller,
            &rig.agent_name(),
            &c2,
            "x",
            vec![group_identity(1)],
        )
        .await;
        let logs = captured_logs();
        assert!(
            logs.contains("authentication requested"),
            "the agent logged nothing:\n{logs}"
        );
        for hidden in [&cookie, &c2, &secret, &wrong] {
            assert!(!logs.contains(hidden.as_str()), "a secret reached the logs");
        }
    });
}

#[test]
fn polkit_begin_script_drives_the_agent() {
    // rig/polkit_begin.py is the agent's out-of-process caller (polkit's role).
    let Ok(script) = std::env::var("PIKKO_POLKIT_BEGIN") else {
        panic!("PIKKO_POLKIT_BEGIN: run these tests through t_polkit_core.sh");
    };
    let (rig, ui, secret) = block_on(async {
        let secret = random_secret();
        let ui = TestUi::new(vec![pw(&secret)]);
        let rig = start(my_uid(), ui.clone(), FixtureHelper::new(&secret)).await;
        (rig, ui, secret)
    });
    let cookie = uniq("cookie");
    let me = my_uid();
    let out = std::process::Command::new("python3")
        .arg("-I")
        .arg(&script)
        .args([&rig.agent_name(), &cookie, "From the script"])
        .args([(me + 5).to_string(), me.to_string()])
        .output()
        .expect("run polkit_begin.py");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "OK",
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(ui.asks()[0].0.message, "From the script");
    assert!(calls_log().contains(&format!("cookie={cookie} identity=unix-user:{me}")));
    let _ = (secret, Arc::strong_count(&ui));
}
