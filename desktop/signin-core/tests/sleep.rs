use pikko_signin_core::sleep::*;
use std::time::{Duration, Instant};

#[test]
fn sleep_waits_for_covered_then_releases_inhibitor() {
    let mut g = SleepGate::new();
    let t = Instant::now();
    assert_eq!(
        g.step(SleepInput::PrepareForSleep(true), t),
        vec![SleepCmd::RequestLock]
    );
    assert_eq!(
        g.step(SleepInput::Covered(true), t),
        vec![SleepCmd::ReleaseInhibitor]
    );
}

#[test]
fn already_covered_releases_at_once() {
    let mut g = SleepGate::new();
    let t = Instant::now();
    g.step(SleepInput::Covered(true), t);
    assert_eq!(
        g.step(SleepInput::PrepareForSleep(true), t),
        vec![SleepCmd::ReleaseInhibitor]
    );
}

#[test]
fn sleep_released_after_timeout_and_lock_still_requested() {
    let mut g = SleepGate::new();
    let t = Instant::now();
    assert_eq!(
        g.step(SleepInput::PrepareForSleep(true), t),
        vec![SleepCmd::RequestLock]
    );
    assert_eq!(g.step(SleepInput::Tick, t + Duration::from_secs(3)), vec![]);
    let out = g.step(SleepInput::Tick, t + SLEEP_LOCK_WAIT);
    assert_eq!(out, vec![SleepCmd::ReleaseInhibitor]);
    // Nothing cancels the lock request; releasing happens only once.
    assert_eq!(g.step(SleepInput::Tick, t + Duration::from_secs(9)), vec![]);
}

#[test]
fn resume_retakes_inhibitor() {
    let mut g = SleepGate::new();
    let t = Instant::now();
    g.step(SleepInput::PrepareForSleep(true), t);
    assert_eq!(
        g.step(SleepInput::PrepareForSleep(false), t),
        vec![SleepCmd::TakeInhibitor]
    );
}
