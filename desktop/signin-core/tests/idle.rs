use pikko_signin_core::idle::*;
use std::time::{Duration, Instant};

fn s(n: u64) -> Duration {
    Duration::from_secs(n)
}

#[test]
fn screen_off_after_5_min_on_battery() {
    let mut m = IdleMachine::new(IdlePolicy::default());
    let t = Instant::now();
    m.step(IdleInput::OnBattery(true), t);
    assert_eq!(m.screen_off_timeout(), Some(s(300)));
    m.step(IdleInput::OnBattery(false), t);
    assert_eq!(m.screen_off_timeout(), Some(s(600)));
}

#[test]
fn lock_one_minute_after_screen_off() {
    let mut m = IdleMachine::new(IdlePolicy::default());
    let t = Instant::now();
    assert_eq!(
        m.step(IdleInput::ScreenIdle, t),
        vec![IdleAction::ScreenOff]
    );
    assert_eq!(m.step(IdleInput::Tick, t + s(59)), vec![]);
    assert_eq!(m.step(IdleInput::Tick, t + s(60)), vec![IdleAction::Lock]);
}

#[test]
fn resume_within_the_minute_cancels_lock() {
    let mut m = IdleMachine::new(IdlePolicy::default());
    let t = Instant::now();
    m.step(IdleInput::ScreenIdle, t);
    assert_eq!(
        m.step(IdleInput::Resumed, t + s(10)),
        vec![IdleAction::ScreenOn]
    );
    assert_eq!(m.step(IdleInput::Tick, t + s(120)), vec![]);
}

#[test]
fn inhibited_never_screen_off() {
    let mut m = IdleMachine::new(IdlePolicy::default());
    let t = Instant::now();
    m.step(IdleInput::Inhibited(true), t);
    assert_eq!(m.step(IdleInput::ScreenIdle, t), vec![]);
    assert_eq!(m.step(IdleInput::Tick, t + s(600)), vec![]);
}

#[test]
fn already_locked_does_not_lock_again() {
    let mut m = IdleMachine::new(IdlePolicy::default());
    let t = Instant::now();
    m.step(IdleInput::Locked(true), t);
    m.step(IdleInput::ScreenIdle, t);
    assert_eq!(m.step(IdleInput::Tick, t + s(120)), vec![]);
}

#[test]
fn zero_means_never() {
    let p = IdlePolicy {
        screen_off_battery: Duration::ZERO,
        screen_off_power: Duration::ZERO,
        lock_after_off: Duration::ZERO,
    };
    let mut m = IdleMachine::new(p);
    let t = Instant::now();
    assert_eq!(m.screen_off_timeout(), None);
    assert_eq!(m.step(IdleInput::ScreenIdle, t), vec![]);
    assert_eq!(m.step(IdleInput::Tick, t + s(10_000)), vec![]);

    let p = IdlePolicy {
        lock_after_off: Duration::ZERO,
        ..IdlePolicy::default()
    };
    let mut m = IdleMachine::new(p);
    assert_eq!(
        m.step(IdleInput::ScreenIdle, t),
        vec![IdleAction::ScreenOff]
    );
    assert_eq!(m.step(IdleInput::Tick, t + s(10_000)), vec![]);
}

#[test]
fn lock_fires_once() {
    let mut m = IdleMachine::new(IdlePolicy::default());
    let t = Instant::now();
    m.step(IdleInput::ScreenIdle, t);
    assert_eq!(m.step(IdleInput::Tick, t + s(60)), vec![IdleAction::Lock]);
    assert_eq!(m.step(IdleInput::Tick, t + s(61)), vec![]);
    assert_eq!(m.step(IdleInput::Tick, t + s(500)), vec![]);
}
