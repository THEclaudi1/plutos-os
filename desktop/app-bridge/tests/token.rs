use std::collections::HashSet;

use pikko_app_bridge::token::TokenTable;

#[test]
fn tokens_are_unique_and_unguessable_length() {
    let mut t = TokenTable::new();
    let mut seen = HashSet::new();
    for i in 0..1000u32 {
        let tok = t.issue(i);
        assert_eq!(tok.len(), 32, "{tok}");
        assert!(
            tok.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert!(seen.insert(tok));
    }
}

#[test]
fn same_target_gets_the_same_token() {
    let mut t = TokenTable::new();
    let a = t.issue("a".to_string());
    let b = t.issue("b".to_string());
    assert_ne!(a, b);
    assert_eq!(t.issue("a".to_string()), a);
    assert_eq!(t.len(), 2);
}

#[test]
fn tokens_survive_issuing_others() {
    let mut t = TokenTable::new();
    let first = t.issue("/home/k/Documents/a.txt".to_string());
    for i in 0..500 {
        t.issue(format!("/home/k/Pictures/{i}.png"));
    }
    assert_eq!(
        t.get(&first).map(String::as_str),
        Some("/home/k/Documents/a.txt")
    );
    assert_eq!(t.get("nope"), None);
}

#[test]
fn retain_drops_matching_targets() {
    let mut t = TokenTable::new();
    let keep = t.issue("/home/k/a".to_string());
    let usb1 = t.issue("/media/k/USB/a".to_string());
    let usb2 = t.issue("/media/k/USB/b".to_string());
    t.retain(|p| !p.starts_with("/media/k/USB"));
    assert!(t.get(&keep).is_some());
    assert!(t.get(&usb1).is_none() && t.get(&usb2).is_none());
    assert_eq!(t.len(), 1);
    // A dropped target gets a fresh token if it comes back.
    let again = t.issue("/media/k/USB/a".to_string());
    assert_ne!(again, usb1);
}

#[test]
fn forget_removes_one() {
    let mut t = TokenTable::new();
    let a = t.issue(1u32);
    let b = t.issue(2u32);
    t.forget(&a);
    assert!(t.get(&a).is_none());
    assert_eq!(t.get(&b), Some(&2));
    t.forget(&a); // forgetting twice is harmless
    assert_ne!(t.issue(1u32), a);
}

#[test]
fn cap_drops_oldest() {
    let mut t = TokenTable::with_cap(3);
    let toks: Vec<String> = (0..3u32).map(|i| t.issue(i)).collect();
    let fourth = t.issue(3u32);
    assert_eq!(t.len(), 3);
    assert!(t.get(&toks[0]).is_none(), "the oldest went");
    assert!(t.get(&toks[1]).is_some() && t.get(&toks[2]).is_some());
    assert!(t.get(&fourth).is_some());
    // The default cap is 20 000.
    let mut big = TokenTable::new();
    let first = big.issue(0u32);
    for i in 1..=20_000u32 {
        big.issue(i);
    }
    assert_eq!(big.len(), 20_000);
    assert!(big.get(&first).is_none());
}
