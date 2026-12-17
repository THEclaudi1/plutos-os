mod common;
use common::*;
use pikko_doc::*;

fn refused(e: Result<(), DocError>) {
    assert!(
        matches!(e, Err(DocError::Refused(_))),
        "expected Refused, got {e:?}"
    );
}

#[test]
fn function_outside_the_list_refused() {
    let names = ["Sheet1"];
    refused(validate_cell_input("=FOO(A1)", &names));
    refused(validate_cell_input("=EXEC(\"x\")", &names));
    assert!(validate_cell_input("=sum(A1)", &names).is_ok());
    assert_eq!(
        normalize_formula("=sum(a1)+\"sum(x)\""),
        "=SUM(a1)+\"sum(x)\""
    );
    refused(validate(&book(&["=FOO(A1)"])));
}

#[test]
fn allowed_functions_are_exactly_the_documented_nineteen() {
    let want = [
        "SUM", "AVERAGE", "MIN", "MAX", "COUNT", "COUNTA", "IF", "AND", "OR", "ROUND", "ABS",
        "VLOOKUP", "SUMIF", "COUNTIF", "CONCAT", "LEFT", "RIGHT", "LEN", "TODAY",
    ];
    assert_eq!(ALLOWED_FUNCTIONS, &want);
    assert_eq!(ALLOWED_FUNCTIONS.len(), 19);
}

#[test]
fn formula_injection_and_external_refs_refused() {
    let names = ["Sheet1", "Data Sheet"];
    for bad in [
        "=cmd|' /C calc'!A0",
        "=WEBSERVICE(\"http://x\")",
        "=HYPERLINK(\"http://x\",\"y\")",
        "=[book.xlsx]Sheet1!A1",
        "=Nope!A1",
        "=INDIRECT(\"A1\")",
        "=CALL(\"x\")",
        "='Missing Sheet'!A1",
        "=_xlfn.WEBSERVICE(\"http://x\")",
        "=_xlws.WEBSERVICE(\"http://x\")",
        "=_FOO(1)",
        "=FOO (A1)",
        "=_xlfn.SUM(A1)",
        "=my_call(1)",
        "=SUM (A1)+EXEC (1)",
    ] {
        refused(validate_cell_input(bad, &names));
    }
    assert!(validate_cell_input("=SUM(A1:A3)", &names).is_ok());
    assert!(validate_cell_input("=SUM (A1:A3)", &names).is_ok());
    assert!(validate_cell_input("=SUM(Sheet1!A1:A3)", &names).is_ok());
    assert!(validate_cell_input("='Data Sheet'!B2", &names).is_ok());
    assert!(validate_cell_input("plain text, 12, not a formula", &names).is_ok());
}

#[test]
fn links_must_be_https_or_mailto() {
    for bad in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "http://example.org",
    ] {
        let c = doc(vec![Block::Paragraph {
            align: Align::Left,
            runs: vec![Run {
                link: Some(bad.into()),
                ..run("x")
            }],
        }]);
        refused(validate(&c));
    }
    for good in ["https://example.org/a", "mailto:a@example.org"] {
        let c = doc(vec![Block::Paragraph {
            align: Align::Left,
            runs: vec![Run {
                link: Some(good.into()),
                ..run("x")
            }],
        }]);
        assert!(validate(&c).is_ok());
    }
}

#[test]
fn svg_and_mislabelled_assets_refused() {
    // A PNG is a PNG whatever it is called; names never matter.
    let img = png(10, 10);
    let id = AssetId::of(&img);
    let mut ok = doc(vec![Block::Image {
        asset: id.clone(),
        alt: "a.svg".into(),
        width_pct: 100,
    }]);
    ok.assets.insert(id, img);
    assert!(validate(&ok).is_ok());

    let svg = b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>".to_vec();
    let id = AssetId::of(&svg);
    let mut bad = doc(vec![Block::Image {
        asset: id.clone(),
        alt: "a.png".into(),
        width_pct: 100,
    }]);
    bad.assets.insert(id, svg);
    refused(validate(&bad));
}

#[test]
fn oversize_picture_by_pixels_refused() {
    let img = png(5000, 5000);
    let id = AssetId::of(&img);
    let mut c = doc(vec![Block::Image {
        asset: id.clone(),
        alt: String::new(),
        width_pct: 100,
    }]);
    c.assets.insert(id, img);
    assert!(matches!(validate(&c), Err(DocError::TooBig(_))));
}

#[test]
fn oversize_table_refused() {
    let cell = vec![run("x")];
    let big = doc(vec![Block::Table {
        header_rows: 0,
        rows: vec![vec![cell.clone(); 10_001]],
    }]);
    assert!(matches!(validate(&big), Err(DocError::TooBig(_))));
    let edge = doc(vec![Block::Table {
        header_rows: 0,
        rows: vec![vec![cell; 10_000]],
    }]);
    assert!(validate(&edge).is_ok());
}

#[test]
fn too_many_blocks() {
    let c = doc(vec![Block::PageBreak; MAX_BLOCKS + 1]);
    assert!(matches!(validate(&c), Err(DocError::TooBig(_))));
    assert!(validate(&doc(vec![Block::PageBreak; MAX_BLOCKS])).is_ok());
}

#[test]
fn unknown_field_and_wrong_version_refused() {
    // Unknown field: refused when the file is loaded.
    let json = br#"{"format_version":1,"title":"T","page":"A4","blocks":[],"macro":"x"}"#;
    let bytes = zip_of(&[("body.json", json)]);
    assert!(matches!(load(&bytes), Err(DocError::Malformed(_))));
    // Unknown field inside a block.
    let json =
        br#"{"format_version":1,"title":"T","page":"A4","blocks":[{"type":"page_break","x":1}]}"#;
    assert!(load(&zip_of(&[("body.json", json)])).is_err());
    // Wrong version: loads, then validate refuses.
    let json = br#"{"format_version":2,"title":"T","page":"A4","blocks":[]}"#;
    let c = load(&zip_of(&[("body.json", json)])).unwrap();
    refused(validate(&c));
    let mut c = doc(vec![]);
    if let Body::Doc(d) = &mut c.body {
        d.format_version = 0;
    }
    refused(validate(&c));
    assert!(save(&c).is_err());
}
