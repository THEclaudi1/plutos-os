mod common;
use common::*;
use pikko_doc::*;

const BODY: &[u8] = br#"{"format_version":1,"title":"T","page":"A4","blocks":[]}"#;

#[test]
fn zip_bomb_refused() {
    // Four 17 MB parts of zeros: each under the per-picture cap, together past the 64 MB cap.
    // Deflated, the whole file is a tiny fraction of its unpacked size.
    let zeros = vec![0u8; 17 * 1024 * 1024];
    let names: Vec<String> = (0..4)
        .map(|i| format!("assets/{}", format!("{i:x}").repeat(64)))
        .collect();
    let mut entries: Vec<(&str, &[u8])> = vec![("body.json", BODY)];
    for n in &names {
        entries.push((n.as_str(), &zeros));
    }
    let bytes = zip_of(&entries);
    assert!(
        bytes.len() < 200 * 1024,
        "the bomb should be small, was {}",
        bytes.len()
    );
    assert!(matches!(load(&bytes), Err(DocError::TooBig(_))));
}

#[test]
fn single_part_over_its_cap_refused() {
    let big = vec![b' '; MAX_BODY_BYTES + 1];
    assert!(matches!(
        load(&zip_of(&[("body.json", &big)])),
        Err(DocError::TooBig(_))
    ));
}

#[test]
fn path_traversal_entry_refused() {
    for bad in ["../x", "assets/../body.json", "/abs", "a\\b", "extra.txt"] {
        let bytes = zip_of(&[("body.json", BODY), (bad, b"x")]);
        assert!(matches!(load(&bytes), Err(DocError::Refused(_))), "{bad}");
    }
}

#[test]
fn not_a_zip_and_missing_body() {
    assert!(matches!(load(b"hello"), Err(DocError::Malformed(_))));
    assert!(matches!(load(&zip_of(&[])), Err(DocError::Malformed(_))));
}

#[test]
fn extensions_are_the_documented_ones() {
    assert_eq!(Kind::Doc.extension(), "pikkodoc");
    assert_eq!(Kind::Sheet.extension(), "pikkosheet");
    assert_eq!(Kind::Deck.extension(), "pikkoslides");
}
