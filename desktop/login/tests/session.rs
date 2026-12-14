#![cfg(target_os = "linux")]
mod common;

use std::sync::Mutex;

use common::*;
use futures_util::StreamExt;
use pikko_login::session::{
    SessionRef, locked_hint, locked_hint_stream, own_session, own_session_with, set_locked_hint,
};
use zbus::Variant;

// own_session reads the process environment; tests that change it take turns.
static ENV: Mutex<()> = Mutex::new(());

fn with_env<T>(id: Option<&str>, f: impl FnOnce() -> T) -> T {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: every test that touches XDG_SESSION_ID holds ENV.
    unsafe {
        match id {
            Some(v) => std::env::set_var("XDG_SESSION_ID", v),
            None => std::env::remove_var("XDG_SESSION_ID"),
        }
    }
    f()
}

#[test]
fn uses_xdg_session_id_and_never_self() {
    let r = with_env(Some("3"), || {
        block_on(async {
            let c = system().await;
            // A direct call on session/self fails in the mock.
            let direct = c
                .call_method(
                    Some("org.freedesktop.login1"),
                    "/org/freedesktop/login1/session/self",
                    Some("org.freedesktop.login1.Session"),
                    "SetLockedHint",
                    &(true,),
                )
                .await;
            assert!(direct.is_err(), "the mock must refuse session/self");
            own_session(&c).await.unwrap()
        })
    });
    assert_eq!(r.id, "3");
    assert_eq!(r.path.as_str(), "/org/freedesktop/login1/session/_3");
    assert!(log_has("CALL GetSession /org/freedesktop/login1 3"));
    assert!(!logind_log().contains("session/self"));
}

#[test]
fn falls_back_to_user_display_when_env_unset() {
    let r = with_env(None, || {
        block_on(async { own_session(&system().await).await.unwrap() })
    });
    assert_eq!(r.id, "3");
    assert!(log_has("CALL GetUser /org/freedesktop/login1 1000"));
}

#[test]
fn refuses_a_session_of_another_uid() {
    block_on(async {
        let c = system().await;
        add_session(&c, "41", "seat0", 2000, "other").await;
        let e = own_session_with(&c, Some("41")).await;
        assert!(e.is_err(), "another uid's session must be refused");
    });
}

#[test]
fn refuses_a_remote_session() {
    block_on(async {
        let c = system().await;
        add_session(&c, "42", "seat0", 1000, "ubuntu").await;
        set_prop(&c, "42", "Remote", Variant::from(true)).await;
        let e = own_session_with(&c, Some("42")).await;
        assert!(e.is_err(), "a remote session must be refused");
    });
}

#[test]
fn set_locked_hint_calls_the_exact_session_path() {
    block_on(async {
        let c = system().await;
        let r = own_session_with(&c, Some("3")).await.unwrap();
        set_locked_hint(&c, &r, true).await.unwrap();
        assert!(log_has(
            "CALL SetLockedHint /org/freedesktop/login1/session/_3 true"
        ));
        assert!(locked_hint(&c, &r).await.unwrap());
        set_locked_hint(&c, &r, false).await.unwrap();
        assert!(!locked_hint(&c, &r).await.unwrap());
    });
}

#[test]
fn locked_hint_stream_reports_changes() {
    block_on(async {
        let c = system().await;
        add_session(&c, "43", "seat0", 1000, "ubuntu").await;
        let r: SessionRef = own_session_with(&c, Some("43")).await.unwrap();
        let mut s = Box::pin(locked_hint_stream(&c, &r));
        let trigger = async {
            async_io::Timer::after(std::time::Duration::from_millis(500)).await;
            set_locked_hint(&c, &r, true).await.unwrap();
            async_io::Timer::after(std::time::Duration::from_millis(200)).await;
            set_locked_hint(&c, &r, false).await.unwrap();
        };
        let collect = async {
            let a = s.next().await;
            let b = s.next().await;
            (a, b)
        };
        let timeout = async {
            async_io::Timer::after(std::time::Duration::from_secs(10)).await;
            (None, None)
        };
        let ((a, b), _) = futures_util::future::join(
            futures_util::future::select(Box::pin(collect), Box::pin(timeout))
                .map(|e| e.factor_first().0),
            trigger,
        )
        .await;
        assert_eq!((a, b), (Some(true), Some(false)));
    });
}

use futures_util::FutureExt;
