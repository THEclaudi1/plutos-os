mod common;
use pikko_win_core::actions::*;
use std::cell::RefCell;

const ALL: [ActionId; 5] = [
    ActionId::SuspendBitLocker,
    ActionId::DisableFastStartup,
    ActionId::DisableHibernation,
    ActionId::SafeBootOn,
    ActionId::SafeBootOff,
];

#[test]
fn actions_are_a_fixed_table_with_no_user_text() {
    assert_eq!(argv(ActionId::SuspendBitLocker), &["manage-bde", "-protectors", "-disable", "C:", "-RebootCount", "2"]);
    assert_eq!(argv(ActionId::DisableHibernation), &["powercfg", "/hibernate", "off"]);
    assert_eq!(argv(ActionId::DisableFastStartup), argv(ActionId::DisableHibernation));
    assert_eq!(argv(ActionId::SafeBootOn), &["bcdedit", "/set", "{current}", "safeboot", "minimal"]);
    assert_eq!(argv(ActionId::SafeBootOff), &["bcdedit", "/deletevalue", "{current}", "safeboot"]);
    for a in ALL {
        for v in argv(a) {
            // No format placeholders; the only braces are the fixed {current}.
            assert!(!v.contains("%") && !v.contains("{}") && !v.contains("{0"), "{v}");
            if v.contains('{') {
                assert_eq!(*v, "{current}");
            }
            assert!(!v.contains(['&', '|', ';', '$', '`', '"', '\n']), "{v}");
        }
    }
}

struct Rec(RefCell<Vec<Vec<String>>>);
impl CommandRunner for Rec {
    fn run(&self, argv: &[&str]) -> Result<i32, String> {
        self.0.borrow_mut().push(argv.iter().map(|s| s.to_string()).collect());
        Ok(0)
    }
}

#[test]
fn action_needs_confirmation_token() {
    let r = Rec(RefCell::new(vec![]));
    assert_eq!(run_action(ActionId::SafeBootOn, None, &r), Err(ActionError::NeedsConfirmation));
    // A wrong word and a token for another action both fail.
    assert!(Confirmation::new(ActionId::SafeBootOn, "ok").is_none());
    let other = Confirmation::new(ActionId::SafeBootOff, confirm_word(ActionId::SafeBootOff)).unwrap();
    assert_eq!(run_action(ActionId::SafeBootOn, Some(&other), &r), Err(ActionError::NeedsConfirmation));
    assert!(r.0.borrow().is_empty(), "nothing ran without a valid token");
    let ok = Confirmation::new(ActionId::SafeBootOn, confirm_word(ActionId::SafeBootOn)).unwrap();
    assert_eq!(run_action(ActionId::SafeBootOn, Some(&ok), &r), Ok(0));
    assert_eq!(r.0.borrow().len(), 1);
    assert_eq!(r.0.borrow()[0], vec!["bcdedit", "/set", "{current}", "safeboot", "minimal"]);
}

#[test]
fn backup_skip_needs_i_understand() {
    assert!(Backup::skip("").is_err());
    assert!(Backup::skip("yes").is_err());
    assert!(Backup::skip("I understand it").is_err());
    assert_eq!(Backup::skip("I understand").unwrap(), Backup::Skipped);
    assert_eq!(Backup::skip("  I understand ").unwrap(), Backup::Skipped);
    assert_eq!(Backup::acknowledged(), Backup::Acknowledged);
}
