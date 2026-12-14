mod common;
use common::*;
use pikko_win_core::actions::Backup;
use pikko_win_core::checks::*;
use pikko_win_core::shrink::*;
use std::cell::RefCell;

const G: u64 = 1024;

/// Records only the two storage calls; there is no other method to call.
struct FakeShrinker<'a> {
    calls: RefCell<Vec<String>>,
    range: (u64, u64),
    probe: &'a Fake,
    gives_back: u64,
}
impl Shrinker for FakeShrinker<'_> {
    fn supported_range_mb(&self) -> Result<(u64, u64), ShrinkError> {
        self.calls.borrow_mut().push("range".into());
        Ok(self.range)
    }
    fn resize_system_volume_mb(&self, new_mb: u64) -> Result<(), ShrinkError> {
        self.calls.borrow_mut().push(format!("resize:{new_mb}"));
        *self.probe.unalloc.borrow_mut() += self.gives_back;
        Ok(())
    }
}
fn shrinker<'a>(p: &'a Fake, gives_back: u64) -> FakeShrinker<'a> {
    FakeShrinker { calls: RefCell::new(vec![]), range: p.range, probe: p, gives_back }
}
fn tokens(plan: &ShrinkPlan) -> (ShrinkConfirmation, Backup) {
    (ShrinkConfirmation::new(plan, SHRINK_CONFIRM_WORD).unwrap(), Backup::acknowledged())
}

#[test]
fn shrink_never_below_windows_reported_minimum() {
    let p = good(); // smallest 60 GB, current 200 GB
    // Asking for 130 GB would need C: at 70 GB: exactly minimum + 10 GB margin.
    let plan = shrink_plan(&p, 130 * G).unwrap();
    assert_eq!(plan.new_mb, 70 * G);
    // One MB more would go below the margin: refused.
    assert!(matches!(shrink_plan(&p, 130 * G + 1), Err(ShrinkRefusal::NotEnough { .. })));
    // Plan fine on the probe, but Windows' own answer at run time is higher:
    // refuse and never call resize.
    let mut s = shrinker(&p, 0);
    s.range = (65 * G, 200 * G);
    let (c, b) = tokens(&plan);
    let r = run_shrink(&plan, &p, &s, Some(&c), Some(&b));
    assert!(matches!(r, Err(ShrinkRefusal::NotEnough { .. })));
    assert_eq!(*s.calls.borrow(), vec!["range"]);
}

#[test]
fn shrink_refused_when_bitlocker_on() {
    let mut p = good();
    p.bl = BitLocker::On;
    match shrink_plan(&p, 50 * G) {
        Err(ShrinkRefusal::BitLocker { steps }) => assert!(steps.join(" ").to_lowercase().contains("suspend")),
        other => panic!("{other:?}"),
    }
    // Suspended is fine.
    p.bl = BitLocker::Suspended;
    assert!(shrink_plan(&p, 50 * G).is_ok());
    // Locked again between plan and run: refused and nothing is called.
    let plan = shrink_plan(&p, 50 * G).unwrap();
    p.bl = BitLocker::On;
    let s = shrinker(&p, 0);
    let (c, b) = tokens(&plan);
    assert!(matches!(run_shrink(&plan, &p, &s, Some(&c), Some(&b)), Err(ShrinkRefusal::BitLocker { .. })));
    assert!(s.calls.borrow().is_empty());
}

#[test]
fn shrink_needs_confirmation_token_and_backup_ack() {
    let p = good();
    let plan = shrink_plan(&p, 50 * G).unwrap();
    let s = shrinker(&p, 50 * G);
    let (c, b) = tokens(&plan);
    assert_eq!(run_shrink(&plan, &p, &s, None, Some(&b)), Err(ShrinkRefusal::NeedConfirmation));
    assert_eq!(run_shrink(&plan, &p, &s, Some(&c), None), Err(ShrinkRefusal::NeedBackup));
    assert!(ShrinkConfirmation::new(&plan, "ok").is_none());
    // A token made for another plan does not work.
    let other = shrink_plan(&p, 60 * G).unwrap();
    let (c2, _) = tokens(&other);
    assert_eq!(run_shrink(&plan, &p, &s, Some(&c2), Some(&b)), Err(ShrinkRefusal::NeedConfirmation));
    assert!(s.calls.borrow().is_empty(), "nothing touched without both");
    // Skipping the backup with "I understand" is accepted.
    let skip = Backup::skip("I understand").unwrap();
    assert!(run_shrink(&plan, &p, &s, Some(&c), Some(&skip)).is_ok());
}

#[test]
fn shrink_amount_is_a_number_and_goes_through_the_storage_api_not_a_shell() {
    let p = good();
    let plan = shrink_plan(&p, 50 * G).unwrap();
    assert_eq!(plan.new_mb, 150 * G);
    let s = shrinker(&p, 50 * G);
    let (c, b) = tokens(&plan);
    run_shrink(&plan, &p, &s, Some(&c), Some(&b)).unwrap();
    // Exactly the two calls, in order; the amount is the plan's number.
    assert_eq!(*s.calls.borrow(), vec!["range".to_string(), format!("resize:{}", 150 * G)]);
    let _: u64 = plan.new_mb; // typed number, no string anywhere in the plan's size
}

#[test]
fn shrink_not_enough_gives_plain_steps_and_offers_replace() {
    let mut p = good();
    p.range = (180 * G, 200 * G); // can only give back 20 GB
    match shrink_plan(&p, 50 * G) {
        Err(r @ ShrinkRefusal::NotEnough { .. }) => {
            let w = r.words();
            let lower = w.to_lowercase();
            assert!(lower.contains("replace"));
            assert!(lower.contains("disk cleanup"));
            assert!(lower.contains("hibernat"));
            assert!(lower.contains("try again"));
            for j in JARGON {
                assert!(!w.contains(j));
            }
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn shrink_keeps_the_free_extent_at_least_min_linux() {
    let p = good();
    // Asking for less than the minimum still leaves at least MIN_LINUX_MB.
    let plan = shrink_plan(&p, 10 * G).unwrap();
    assert_eq!(plan.want_free_mb, MIN_LINUX_MB);
    // Space already there is used first: nothing to shrink.
    *p.unalloc.borrow_mut() = 45 * G;
    let plan = shrink_plan(&p, 40 * G).unwrap();
    assert!(!plan.resize_needed);
    assert_eq!(plan.new_mb, 200 * G);
    let s = shrinker(&p, 0);
    let (c, b) = tokens(&plan);
    let rep = run_shrink(&plan, &p, &s, Some(&c), Some(&b)).unwrap();
    assert!(s.calls.borrow().is_empty());
    assert_eq!(rep.unallocated_after_mb, 45 * G);
}

#[test]
fn shrink_reports_unallocated_after() {
    let p = good();
    let plan = shrink_plan(&p, 50 * G).unwrap();
    let s = shrinker(&p, 50 * G);
    let (c, b) = tokens(&plan);
    let rep = run_shrink(&plan, &p, &s, Some(&c), Some(&b)).unwrap();
    assert_eq!(rep.unallocated_after_mb, 50 * G);
    assert!(rep.enough);
    assert!(rep.words.contains("50"));
    // Windows gave back less than planned: say so plainly, not "done".
    let p = good();
    let plan = shrink_plan(&p, 50 * G).unwrap();
    let s = shrinker(&p, 20 * G);
    let (c, b) = tokens(&plan);
    let rep = run_shrink(&plan, &p, &s, Some(&c), Some(&b)).unwrap();
    assert_eq!(rep.unallocated_after_mb, 20 * G);
    assert!(!rep.enough);
    assert!(rep.words.to_lowercase().contains("not enough"));
}

#[test]
fn storage_errors_become_plain_words() {
    struct Bad;
    impl Shrinker for Bad {
        fn supported_range_mb(&self) -> Result<(u64, u64), ShrinkError> { Err(ShrinkError::Unsupported("x".into())) }
        fn resize_system_volume_mb(&self, _: u64) -> Result<(), ShrinkError> { unreachable!() }
    }
    let p = good();
    let plan = shrink_plan(&p, 50 * G).unwrap();
    let (c, b) = tokens(&plan);
    let e = run_shrink(&plan, &p, &Bad, Some(&c), Some(&b)).unwrap_err();
    assert!(matches!(e, ShrinkRefusal::WindowsSaid(_)));
    assert!(!e.words().is_empty());
}
