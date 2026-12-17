use pikko_signin_core::words::*;

#[test]
fn power_denied_lists_names() {
    let n = vec!["Ann".to_string(), "Bob".to_string()];
    assert_eq!(
        power_denied_words(GreeterPower::Restart, &n),
        "Other people are signed in (Ann, Bob). Sign in as one of them to restart."
    );
    assert_eq!(
        power_denied_words(GreeterPower::ShutDown, &n[..1]),
        "Other people are signed in (Ann). Sign in as one of them to shut down."
    );
}

#[test]
fn sleep_is_never_denied() {
    assert_eq!(
        power_denied_words(GreeterPower::Sleep, &["Ann".to_string()]),
        ""
    );
}

#[test]
fn forgot_steps_are_fixed() {
    assert_eq!(FORGOT_STEPS.len(), 2);
    assert!(FORGOT_STEPS[1].contains("passwd"));
}
