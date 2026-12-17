use pikko_signin_core::lockview::*;

#[test]
fn request_when_unlocked_sets_hint_and_starts() {
    let v = LockView {
        hint: false,
        unit_active: false,
        covered: false,
    };
    assert_eq!(
        on_request(&v),
        vec![LockCmd::SetHint(true), LockCmd::StartUnit]
    );
}

#[test]
fn request_when_locked_and_unit_dead_resets_and_starts() {
    let v = LockView {
        hint: true,
        unit_active: false,
        covered: true,
    };
    assert_eq!(on_request(&v), vec![LockCmd::ResetFailedThenStartUnit]);
}

#[test]
fn request_when_locked_and_alive_is_noop() {
    let v = LockView {
        hint: true,
        unit_active: true,
        covered: true,
    };
    assert_eq!(on_request(&v), vec![]);
}

#[test]
fn reconcile_restarts_missing_locker() {
    let v = LockView {
        hint: true,
        unit_active: false,
        covered: true,
    };
    assert_eq!(reconcile(&v), vec![LockCmd::ResetFailedThenStartUnit]);
    let ok = LockView {
        hint: true,
        unit_active: true,
        covered: true,
    };
    assert_eq!(reconcile(&ok), vec![]);
    let idle = LockView {
        hint: false,
        unit_active: false,
        covered: false,
    };
    assert_eq!(reconcile(&idle), vec![]);
}

#[test]
fn reconcile_never_clears_the_hint() {
    for bits in 0..8u8 {
        let v = LockView {
            hint: bits & 1 != 0,
            unit_active: bits & 2 != 0,
            covered: bits & 4 != 0,
        };
        assert!(!reconcile(&v).contains(&LockCmd::SetHint(false)), "{v:?}");
        assert!(!on_request(&v).contains(&LockCmd::SetHint(false)), "{v:?}");
    }
}
