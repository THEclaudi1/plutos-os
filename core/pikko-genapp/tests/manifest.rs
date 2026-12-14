use pikko_genapp::{Capability, Manifest, ManifestError, valid_id};

#[test]
fn bad_id_error_is_specific() {
    assert_eq!(Manifest::from_json(&json("Abc")), Err(ManifestError::BadId));
}

fn json(id: &str) -> String {
    format!(
        r#"{{"id":"{id}","name":"Tip","version":1,"entry":"index.html","capabilities":["data"],"icon_letter":"T"}}"#
    )
}

#[test]
fn id_pattern_enforced() {
    for good in ["abc", "my-app-2", &"a".repeat(40), "123"] {
        assert!(valid_id(good), "{good}");
        assert!(Manifest::from_json(&json(good)).is_ok(), "{good}");
    }
    for bad in [
        "",
        "ab",
        &"a".repeat(41),
        "Abc",
        "a b c",
        "a/b",
        "../x",
        "abc.",
        "ab_c",
        "ábc",
        "abc\n",
    ] {
        assert!(!valid_id(bad), "{bad:?}");
        assert!(Manifest::from_json(&json(bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn unknown_capability_refused() {
    let net = json("abc").replace(r#""data""#, r#""network""#);
    assert_eq!(Manifest::from_json(&net), Err(ManifestError::Unreadable));
    let extra = json("abc").replace(
        r#""icon_letter":"T""#,
        r#""icon_letter":"T","permissions":["all"]"#,
    );
    assert_eq!(Manifest::from_json(&extra), Err(ManifestError::Unreadable));
    let ok = Manifest::from_json(&json("abc").replace(r#""data""#, r#""data","notify""#)).unwrap();
    assert_eq!(ok.capabilities, vec![Capability::Data, Capability::Notify]);
}

#[test]
fn entry_and_name_checked() {
    assert!(Manifest::from_json(&json("abc").replace("index.html", "../x.html")).is_err());
    assert!(Manifest::from_json(&json("abc").replace(r#""Tip""#, r#""""#)).is_err());
    assert!(Manifest::from_json(&json("abc").replace(r#""Tip""#, r#""a\nb""#)).is_err());
}
