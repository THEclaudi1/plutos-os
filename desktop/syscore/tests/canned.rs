use pikko_syscore::canned::CannedAsk;

#[test]
fn canned_ask_wire_names_round_trip_and_unknown_is_none() {
    assert_eq!(
        serde_json::to_string(&CannedAsk::FreeUpSpace).unwrap(),
        "\"free-up-space\""
    );
    assert_eq!(
        serde_json::to_string(&CannedAsk::SetUpDevTools).unwrap(),
        "\"set-up-dev-tools\""
    );
    for a in [CannedAsk::FreeUpSpace, CannedAsk::SetUpDevTools] {
        let s = serde_json::to_string(&a).unwrap();
        let back: CannedAsk = serde_json::from_str(&s).unwrap();
        assert_eq!(back, a);
        assert_eq!(CannedAsk::from_wire(s.trim_matches('"')), Some(a));
    }
    assert_eq!(CannedAsk::from_wire("rm-rf"), None);
    assert_eq!(CannedAsk::from_wire(""), None);
}

#[test]
fn canned_text_is_fixed() {
    assert_eq!(
        CannedAsk::FreeUpSpace.text(),
        "Free up space on this computer"
    );
    assert_eq!(CannedAsk::SetUpDevTools.text(), "Set up developer tools");
}

#[test]
fn every_kind_is_listed_once_with_text_and_a_wire_name() {
    assert_eq!(
        CannedAsk::ALL,
        [CannedAsk::FreeUpSpace, CannedAsk::SetUpDevTools]
    );
    for a in CannedAsk::ALL {
        assert!(!a.text().is_empty());
        let wire = serde_json::to_string(&a).unwrap();
        assert_eq!(CannedAsk::from_wire(wire.trim_matches('"')), Some(a));
    }
}
