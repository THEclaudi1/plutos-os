mod common;
use common::*;
use pikko_doc::{Align, Block, Run};
use pikko_ooxml::ops::normalize_blocks;
use pikko_ooxml::*;

fn open(name: &str) -> DocxFile {
    DocxFile::open(&fixture(name)).expect("opens")
}

fn runs_text(b: &Block) -> String {
    match b {
        Block::Paragraph { runs, .. } | Block::Heading { runs, .. } => {
            runs.iter().map(|r| r.text.as_str()).collect()
        }
        _ => String::new(),
    }
}

fn reopen(f: &mut DocxFile) -> (Vec<u8>, DocxFile) {
    let bytes = f.save().expect("saves");
    let again = DocxFile::open(&bytes).expect("reopens");
    (bytes, again)
}

#[test]
fn opening_and_saving_with_no_edit_gives_the_same_file() {
    for name in ["word-report.docx", "word-minimal.docx", "word-prefix.docx"] {
        let original = fixture(name);
        let mut f = DocxFile::open(&original).expect("opens");
        let _ = f.view().expect("view");
        let _ = f.info().expect("info");
        assert_eq!(f.save().expect("saves"), original, "{name}");
    }
}

#[test]
fn the_report_reads_into_the_document_model() {
    let mut f = open("word-report.docx");
    let (d, assets) = f.view().expect("view");
    assert_eq!(d.title, "Lab Report");
    assert_eq!(d.page, pikko_doc::Page::A4);
    let kinds: Vec<&str> = d
        .blocks
        .iter()
        .map(|b| match b {
            Block::Heading { level: 1, .. } => "h1",
            Block::Heading { level: 2, .. } => "h2",
            Block::Heading { .. } => "h?",
            Block::Paragraph { .. } => "p",
            Block::List { ordered: true, .. } => "ol",
            Block::List { ordered: false, .. } => "ul",
            Block::Table { .. } => "table",
            Block::Image { .. } => "img",
            Block::PageBreak => "break",
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "h1", "h1", "p", "h2", "ol", "h2", "ul", "h2", "table", "p", "img", "break", "h1", "p"
        ]
    );
    // Bold, italic and underline reach the runs.
    let Block::Paragraph { runs, .. } = &d.blocks[2] else {
        panic!()
    };
    assert!(runs.iter().any(|r| r.bold && r.text == "concentration"));
    assert!(
        runs.iter()
            .any(|r| r.italic && r.text == "household vinegar")
    );
    assert!(runs.iter().any(|r| r.underline && r.text == "0.1 M NaOH"));
    // Heading with a size and colour.
    let Block::Heading { runs, .. } = &d.blocks[3] else {
        panic!()
    };
    assert_eq!(runs[0].size_pt, Some(14));
    assert_eq!(
        runs[0].color,
        Some(pikko_doc::Rgb {
            r: 0x1F,
            g: 0x4E,
            b: 0x79
        })
    );
    // Lists.
    let Block::List { items, .. } = &d.blocks[4] else {
        panic!()
    };
    assert_eq!(items.len(), 3);
    // Table: a header row, bold header text.
    let Block::Table { header_rows, rows } = &d.blocks[8] else {
        panic!()
    };
    assert_eq!((*header_rows, rows.len(), rows[0].len()), (1, 3, 3));
    assert!(rows[0][0][0].bold && !rows[1][0][0].bold);
    // Link and alignment.
    let Block::Paragraph { align, runs } = &d.blocks[9] else {
        panic!()
    };
    assert_eq!(*align, Align::Justify);
    assert!(
        runs.iter()
            .any(|r| r.link.as_deref() == Some("https://example.org/data"))
    );
    assert!(runs_text(&d.blocks[9]).contains("(page 1)"));
    // The picture came with its bytes.
    let Block::Image {
        asset,
        alt,
        width_pct,
    } = &d.blocks[10]
    else {
        panic!()
    };
    assert!(assets.contains_key(asset));
    assert_eq!(alt, "A red square");
    assert!((20..=30).contains(width_pct));
    // The whole thing is a valid Plutos document.
    let c = pikko_doc::Container {
        kind: pikko_doc::Kind::Doc,
        body: pikko_doc::Body::Doc(d),
        assets,
    };
    pikko_doc::validate(&c).expect("valid Plutos document");
    let packed = pikko_doc::save(&c).expect("packs");
    assert!(pikko_doc::load(&packed).is_ok());
}

#[test]
fn headers_footers_and_comments_are_read_only_extras() {
    let mut f = open("word-report.docx");
    let info = f.info().expect("info");
    assert_eq!(info.headers, ["Chemistry Practical 2026"]);
    assert_eq!(info.footers, ["Asha Rao, Class 12B"]);
    assert_eq!(info.comments.len(), 1);
    assert_eq!(info.comments[0].author, "Mr Iyer");
    assert_eq!(info.comments[0].text, "Add the units here.");
}

fn doc_ops_for_report() -> Vec<(&'static str, Vec<DocOp>)> {
    use pikko_doc::Rgb;
    let range = |block, part, start, end| Range {
        block,
        part,
        start,
        end,
    };
    vec![
        (
            "insert text in a bold run",
            vec![DocOp::InsertText {
                block: 2,
                part: Part::Whole,
                offset: 28,
                text: "!!".into(),
            }],
        ),
        (
            "insert at the start",
            vec![DocOp::InsertText {
                block: 13,
                part: Part::Whole,
                offset: 0,
                text: "Note: ".into(),
            }],
        ),
        (
            "insert at the end",
            vec![DocOp::InsertText {
                block: 13,
                part: Part::Whole,
                offset: 28,
                text: " Done.".into(),
            }],
        ),
        (
            "replace across runs",
            vec![DocOp::ReplaceRange {
                range: range(2, Part::Whole, 6, 40),
                text: "AMOUNT".into(),
            }],
        ),
        (
            "replace inside one run",
            vec![DocOp::ReplaceRange {
                range: range(13, Part::Whole, 4, 11),
                text: "liquid".into(),
            }],
        ),
        (
            "delete a span",
            vec![DocOp::ReplaceRange {
                range: range(13, Part::Whole, 0, 4),
                text: String::new(),
            }],
        ),
        (
            "format a span",
            vec![DocOp::FormatRange {
                range: range(13, Part::Whole, 4, 11),
                format: RunFormat {
                    bold: Some(true),
                    italic: Some(true),
                    color: Some(Some(Rgb { r: 1, g: 2, b: 3 })),
                    size_pt: Some(Some(16)),
                    ..RunFormat::default()
                },
            }],
        ),
        (
            "unbold",
            vec![DocOp::FormatRange {
                range: range(2, Part::Whole, 0, 94),
                format: RunFormat {
                    bold: Some(false),
                    underline: Some(false),
                    ..RunFormat::default()
                },
            }],
        ),
        (
            "list item",
            vec![DocOp::ReplaceRange {
                range: range(4, Part::Item(1), 0, 4),
                text: "Load".into(),
            }],
        ),
        (
            "table cell",
            vec![DocOp::ReplaceRange {
                range: range(8, Part::Cell { row: 1, col: 2 }, 0, 4),
                text: "30.1".into(),
            }],
        ),
        (
            "table header cell",
            vec![DocOp::FormatRange {
                range: range(8, Part::Cell { row: 0, col: 0 }, 0, 5),
                format: RunFormat {
                    italic: Some(true),
                    ..RunFormat::default()
                },
            }],
        ),
        (
            "insert a paragraph",
            vec![DocOp::InsertBlock {
                at: 3,
                block: Block::Paragraph {
                    align: Align::Center,
                    runs: vec![
                        Run {
                            text: "New ".into(),
                            bold: true,
                            ..Run::default()
                        },
                        Run::plain("text"),
                    ],
                },
            }],
        ),
        (
            "insert at the end",
            vec![DocOp::InsertBlock {
                at: 14,
                block: Block::Heading {
                    level: 2,
                    runs: vec![Run::plain("Appendix")],
                },
            }],
        ),
        (
            "insert a table",
            vec![DocOp::InsertBlock {
                at: 9,
                block: Block::Table {
                    header_rows: 1,
                    rows: vec![
                        vec![vec![Run::plain("a")], vec![Run::plain("b")]],
                        vec![vec![Run::plain("1")], vec![Run::plain("2")]],
                    ],
                },
            }],
        ),
        (
            "insert a list",
            vec![DocOp::InsertBlock {
                at: 2,
                block: Block::List {
                    ordered: true,
                    items: vec![vec![Run::plain("one")], vec![Run::plain("two")]],
                },
            }],
        ),
        (
            "insert a page break",
            vec![DocOp::InsertBlock {
                at: 1,
                block: Block::PageBreak,
            }],
        ),
        (
            "insert a link",
            vec![DocOp::InsertBlock {
                at: 2,
                block: Block::Paragraph {
                    align: Align::Left,
                    runs: vec![Run {
                        text: "site".into(),
                        link: Some("https://example.com/x".into()),
                        ..Run::default()
                    }],
                },
            }],
        ),
        ("delete a paragraph", vec![DocOp::DeleteBlock { block: 13 }]),
        ("delete a table", vec![DocOp::DeleteBlock { block: 8 }]),
        ("delete a list", vec![DocOp::DeleteBlock { block: 4 }]),
        (
            "table row at the end",
            vec![DocOp::InsertTableRow {
                block: 8,
                at: 3,
                cells: vec!["3".into(), "0.0".into(), "24.5".into()],
            }],
        ),
        (
            "table row in the middle",
            vec![DocOp::InsertTableRow {
                block: 8,
                at: 1,
                cells: vec!["1b".into(), "0.0".into()],
            }],
        ),
        (
            "heading to paragraph",
            vec![DocOp::SetHeading {
                block: 12,
                level: 0,
            }],
        ),
        (
            "paragraph to heading",
            vec![DocOp::SetHeading { block: 2, level: 3 }],
        ),
        (
            "heading level",
            vec![DocOp::SetHeading { block: 3, level: 1 }],
        ),
        (
            "align",
            vec![DocOp::SetAlign {
                block: 13,
                align: Align::Center,
            }],
        ),
        (
            "several",
            vec![
                DocOp::SetHeading {
                    block: 13,
                    level: 2,
                },
                DocOp::ReplaceRange {
                    range: range(13, Part::Whole, 0, 3),
                    text: "Result".into(),
                },
                DocOp::InsertBlock {
                    at: 14,
                    block: Block::Paragraph {
                        align: Align::Left,
                        runs: vec![Run::plain("end")],
                    },
                },
            ],
        ),
    ]
}

#[test]
fn every_operation_works_the_same_on_a_word_file_and_on_a_plutos_document() {
    for (label, ops) in doc_ops_for_report() {
        let mut f = open("word-report.docx");
        let (mut plutos, _) = f.view().expect("view");
        let want_changes =
            apply_doc_ops(&mut plutos, &ops).unwrap_or_else(|e| panic!("{label}: plutos: {e}"));
        let got_changes = f
            .apply_ops(&ops)
            .unwrap_or_else(|e| panic!("{label}: docx: {e}"));
        assert_eq!(got_changes, want_changes, "{label}: changes");
        assert!(!want_changes.is_empty(), "{label}: something changed");
        let (_bytes, mut again) = reopen(&mut f);
        let (after, _) = again.view().expect("view");
        assert_eq!(
            after.blocks,
            normalize_blocks(&plutos.blocks),
            "{label}: reads back the same"
        );
    }
}

#[test]
fn an_edit_changes_only_the_parts_and_blocks_it_touches() {
    let original = fixture("word-report.docx");
    // A text edit changes the body and nothing else in the package.
    let mut f = DocxFile::open(&original).unwrap();
    f.apply_ops(&[DocOp::ReplaceRange {
        range: Range {
            block: 13,
            part: Part::Whole,
            start: 4,
            end: 11,
        },
        text: "liquid".into(),
    }])
    .unwrap();
    let edited = f.save().unwrap();
    assert_eq!(changed_parts(&original, &edited), ["word/document.xml"]);
    // Every body block but the edited one is the same XML.
    let a = pikko_ooxml::dom::Xml::parse(&parts(&original)["word/document.xml"]).unwrap();
    let b = pikko_ooxml::dom::Xml::parse(&parts(&edited)["word/document.xml"]).unwrap();
    let (ba, bb) = (body_children(&a), body_children(&b));
    let diffs: Vec<usize> = (0..ba.len().max(bb.len()))
        .filter(|i| ba.get(*i) != bb.get(*i))
        .collect();
    assert_eq!(diffs.len(), 1, "one body element changed, got {diffs:?}");
    // Unchanged parts are the same compressed bytes, so a diff of the zips shows nothing else.
    assert_eq!(parts(&original).len(), parts(&edited).len());
}

fn body_children(x: &pikko_ooxml::dom::Xml) -> Vec<pikko_ooxml::dom::Node> {
    x.root().unwrap().child("body").unwrap().children.clone()
}

#[test]
fn a_split_run_keeps_its_properties_and_neighbours() {
    let original = fixture("word-report.docx");
    let mut f = DocxFile::open(&original).unwrap();
    // "concentration" is bold; make the middle of it italic as well.
    f.apply_ops(&[DocOp::FormatRange {
        range: Range {
            block: 2,
            part: Part::Whole,
            start: 16,
            end: 20,
        },
        format: RunFormat {
            italic: Some(true),
            ..RunFormat::default()
        },
    }])
    .unwrap();
    let (_, mut again) = reopen(&mut f);
    let (d, _) = again.view().unwrap();
    let Block::Paragraph { runs, .. } = &d.blocks[2] else {
        panic!()
    };
    let mid = runs.iter().find(|r| r.text == "entr").expect("split out");
    assert!(mid.bold && mid.italic);
    assert!(runs.iter().any(|r| r.text == "conc" && r.bold && !r.italic));
    assert!(
        runs.iter()
            .any(|r| r.text == "ation" && r.bold && !r.italic)
    );
    assert!(
        runs.iter()
            .any(|r| r.text == "household vinegar" && r.italic && !r.bold)
    );
}

#[test]
fn new_lists_headings_and_links_add_only_what_they_need() {
    let original = fixture("word-minimal.docx");
    let mut f = DocxFile::open(&original).unwrap();
    f.apply_ops(&[
        DocOp::InsertBlock {
            at: 0,
            block: Block::List {
                ordered: false,
                items: vec![vec![Run::plain("a")], vec![Run::plain("b")]],
            },
        },
        DocOp::InsertBlock {
            at: 0,
            block: Block::Heading {
                level: 1,
                runs: vec![Run::plain("Title")],
            },
        },
        DocOp::InsertBlock {
            at: 3,
            block: Block::Paragraph {
                align: Align::Left,
                runs: vec![Run {
                    text: "x".into(),
                    link: Some("https://example.org".into()),
                    ..Run::default()
                }],
            },
        },
    ])
    .unwrap();
    let edited = f.save().unwrap();
    let ch = changed_parts(&original, &edited);
    assert_eq!(
        ch,
        [
            "[Content_Types].xml",
            "word/_rels/document.xml.rels",
            "word/document.xml",
            "word/numbering.xml",
            "word/styles.xml"
        ]
    );
    let mut again = DocxFile::open(&edited).unwrap();
    let (d, _) = again.view().unwrap();
    assert!(matches!(&d.blocks[0], Block::Heading { level: 1, .. }));
    assert!(matches!(&d.blocks[1], Block::List { ordered: false, items } if items.len() == 2));
    let Block::Paragraph { runs, .. } = &d.blocks[3] else {
        panic!("{:?}", d.blocks)
    };
    assert_eq!(runs[0].link.as_deref(), Some("https://example.org"));
}

#[test]
fn tabs_and_line_breaks_count_as_characters() {
    let mut f = open("word-minimal.docx");
    let (d, _) = f.view().unwrap();
    assert_eq!(runs_text(&d.blocks[0]), "Hello\t world");
    assert_eq!(runs_text(&d.blocks[1]), "Second line\nafter a break");
    f.apply_ops(&[DocOp::ReplaceRange {
        range: Range {
            block: 1,
            part: Part::Whole,
            start: 12,
            end: 17,
        },
        text: "before".into(),
    }])
    .unwrap();
    let (_, mut again) = reopen(&mut f);
    let (d, _) = again.view().unwrap();
    assert_eq!(runs_text(&d.blocks[1]), "Second line\nbefore a break");
}

#[test]
fn unknown_markup_survives_an_edit() {
    let original = fixture("word-prefix.docx");
    let mut f = DocxFile::open(&original).unwrap();
    let (d, _) = f.view().unwrap();
    // Tracked insertions show, deletions and the control's content stay out of the view.
    assert_eq!(runs_text(&d.blocks[0]), "Plain inserted");
    assert_eq!(d.blocks.len(), 2);
    f.apply_ops(&[DocOp::InsertText {
        block: 0,
        part: Part::Whole,
        offset: 14,
        text: "!".into(),
    }])
    .unwrap();
    let edited = f.save().unwrap();
    let xml = text(&edited, "word/document.xml");
    for keep in [
        "<!-- a comment kept as is -->",
        "<?custom-pi keep?>",
        "mc:AlternateContent",
        "x:sdtContent",
        "x:delText",
        "Control content",
        "x:author=\"Mr Iyer\"",
    ] {
        assert!(xml.contains(keep), "lost {keep}");
    }
    let mut again = DocxFile::open(&edited).unwrap();
    let (d, _) = again.view().unwrap();
    assert_eq!(runs_text(&d.blocks[0]), "Plain inserted!");
}

#[test]
fn a_failed_operation_changes_nothing() {
    let original = fixture("word-report.docx");
    let mut f = DocxFile::open(&original).unwrap();
    let before = f.view().unwrap().0;
    let err = f
        .apply_ops(&[
            DocOp::InsertText {
                block: 2,
                part: Part::Whole,
                offset: 0,
                text: "x".into(),
            },
            DocOp::DeleteBlock { block: 99 },
        ])
        .unwrap_err();
    assert!(matches!(err, OoxmlError::Op(_)), "{err}");
    assert_eq!(f.view().unwrap().0, before);
    assert_eq!(f.save().unwrap(), original);
    for bad in [
        DocOp::ReplaceRange {
            range: Range {
                block: 2,
                part: Part::Whole,
                start: 5,
                end: 9999,
            },
            text: String::new(),
        },
        DocOp::SetHeading { block: 4, level: 1 },
        DocOp::SetHeading { block: 2, level: 4 },
        DocOp::InsertTableRow {
            block: 8,
            at: 0,
            cells: vec![],
        },
        DocOp::InsertTableRow {
            block: 8,
            at: 2,
            cells: vec!["1".into(); 9],
        },
        DocOp::InsertBlock {
            at: 99,
            block: Block::PageBreak,
        },
        DocOp::ReplaceRange {
            range: Range {
                block: 8,
                part: Part::Whole,
                start: 0,
                end: 1,
            },
            text: String::new(),
        },
        DocOp::ReplaceRange {
            range: Range {
                block: 4,
                part: Part::Whole,
                start: 10,
                end: 25,
            },
            text: String::new(),
        },
        DocOp::InsertBlock {
            at: 0,
            block: Block::Image {
                asset: pikko_doc::AssetId::of(b"x"),
                alt: String::new(),
                width_pct: 50,
            },
        },
    ] {
        assert!(f.apply_ops(std::slice::from_ref(&bad)).is_err(), "{bad:?}");
    }
    assert_eq!(f.save().unwrap(), original);
}

#[test]
fn saving_the_view_back_changes_only_what_the_person_changed() {
    let original = fixture("word-report.docx");
    let mut f = DocxFile::open(&original).unwrap();
    let (old, _) = f.view().unwrap();
    let mut new = old.clone();
    // Edit a paragraph, add a bold word, retitle a heading, add a block and a table row.
    if let Block::Paragraph { runs, .. } = &mut new.blocks[13] {
        runs[0].text = "The vinegar is about 0.85 M.".into();
    }
    if let Block::Heading { runs, .. } = &mut new.blocks[12] {
        runs[0].text = "Conclusions".into();
    }
    if let Block::Paragraph { runs, .. } = &mut new.blocks[2] {
        runs.push(Run {
            text: " Added.".into(),
            bold: true,
            ..Run::default()
        });
    }
    new.blocks.insert(
        1,
        Block::Paragraph {
            align: Align::Left,
            runs: vec![Run::plain("Intro line")],
        },
    );
    if let Some(Block::Table { rows, .. }) = new
        .blocks
        .iter_mut()
        .find(|b| matches!(b, Block::Table { .. }))
    {
        rows.push(vec![
            vec![Run::plain("3")],
            vec![Run::plain("0.0")],
            vec![Run::plain("24.5")],
        ]);
    }
    let changes = f.apply_view(&old, &new).expect("saves the view");
    assert!(changes.len() >= 4, "{changes:?}");
    let (bytes, mut again) = reopen(&mut f);
    let (got, _) = again.view().unwrap();
    assert_eq!(got.blocks, normalize_blocks(&new.blocks));
    assert_eq!(changed_parts(&original, &bytes), ["word/document.xml"]);
    // The picture, header, comment and theme are still there, byte for byte.
    let (p0, p1) = (parts(&original), parts(&bytes));
    for k in [
        "word/media/image1.png",
        "word/header1.xml",
        "word/comments.xml",
        "word/theme/theme1.xml",
        "customXml/item1.xml",
    ] {
        assert_eq!(p0[k], p1[k], "{k}");
    }
    // No change at all gives the same file.
    let mut f2 = DocxFile::open(&original).unwrap();
    f2.apply_view(&old, &old).unwrap();
    assert_eq!(f2.save().unwrap(), original);
}

#[test]
fn a_view_change_that_cannot_be_written_is_refused_and_leaves_the_file_alone() {
    let original = fixture("word-report.docx");
    let mut f = DocxFile::open(&original).unwrap();
    let (old, _) = f.view().unwrap();
    let mut new = old.clone();
    if let Block::Paragraph { runs, .. } = &mut new.blocks[13] {
        runs[0].link = Some("https://example.org/new".into());
    }
    let err = f.apply_view(&old, &new).unwrap_err();
    assert!(matches!(err, OoxmlError::Unsupported(_)), "{err}");
    assert_eq!(f.save().unwrap(), original);
}

#[test]
fn macro_and_password_files_are_never_written() {
    let docm = fixture("macro.docm");
    let mut f = DocxFile::open(&docm).expect("opens to read");
    assert_eq!(f.read_only(), Some(ReadOnlyReason::Macros));
    assert_eq!(f.view().unwrap().0.blocks.len(), 1);
    assert!(matches!(
        f.apply_ops(&[DocOp::DeleteBlock { block: 0 }]),
        Err(OoxmlError::ReadOnly(_))
    ));
    assert!(matches!(f.save(), Err(OoxmlError::ReadOnly(_))));
    let msg = f.save().unwrap_err().to_string();
    assert!(msg.contains("macros"), "{msg}");
    match DocxFile::open(&fixture("encrypted.docx")) {
        Err(e) => {
            assert_eq!(e, OoxmlError::Encrypted);
            assert!(e.to_string().contains("password"));
        }
        Ok(_) => panic!("opened a password-protected file"),
    }
}

#[test]
fn it_is_not_a_spreadsheet_or_a_zip() {
    assert!(DocxFile::open(&fixture("excel-minimal.xlsx")).is_err());
    assert!(DocxFile::open(b"hello").is_err());
    assert!(DocxFile::open(&[]).is_err());
}
