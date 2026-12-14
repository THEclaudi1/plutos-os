mod common;
use common::*;
use pikko_ooxml::dom::Xml;
use pikko_ooxml::*;
use std::io::{Cursor, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn zip_of(entries: Vec<(String, Vec<u8>)>) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, d) in entries {
        w.start_file(
            n,
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated),
        )
        .unwrap();
        w.write_all(&d).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn minimal_docx_with(extra: Vec<(String, Vec<u8>)>) -> Vec<u8> {
    let mut v: Vec<(String, Vec<u8>)> = parts(&fixture("word-minimal.docx")).into_iter().collect();
    v.extend(extra);
    zip_of(v)
}

#[test]
fn a_zip_bomb_is_refused_not_unpacked() {
    // 100 MB of zeros packs to about 100 KB.
    let bomb = minimal_docx_with(vec![(
        "word/media/big.bin".into(),
        vec![0u8; 100 * 1024 * 1024],
    )]);
    assert!(bomb.len() < 1024 * 1024, "{}", bomb.len());
    for r in [DocxFile::open(&bomb).err(), XlsxFile::open(&bomb).err()] {
        assert!(matches!(r, Some(OoxmlError::TooBig(_))), "{r:?}");
    }
    // The same bomb as the document part itself.
    let bomb = with_part(
        &fixture("word-minimal.docx"),
        "word/document.xml",
        &vec![b' '; 100 * 1024 * 1024],
    );
    assert!(DocxFile::open(&bomb).is_err());
}

#[test]
fn a_file_with_too_many_parts_or_too_big_is_refused() {
    let many: Vec<(String, Vec<u8>)> = (0..10_050)
        .map(|i| (format!("x/{i}.txt"), b"a".to_vec()))
        .collect();
    assert!(matches!(
        DocxFile::open(&minimal_docx_with(many)),
        Err(OoxmlError::TooBig(_))
    ));
    let mut huge = b"PK\x03\x04".to_vec();
    huge.resize(65 * 1024 * 1024, 7);
    assert!(matches!(DocxFile::open(&huge), Err(OoxmlError::TooBig(_))));
    assert!(matches!(XlsxFile::open(&huge), Err(OoxmlError::TooBig(_))));
}

#[test]
fn unsafe_part_names_are_refused() {
    for name in ["../evil.xml", "a/../../b.xml", "/abs.xml", "a\\b.xml"] {
        let z = minimal_docx_with(vec![(name.to_string(), b"x".to_vec())]);
        assert!(DocxFile::open(&z).is_err(), "{name}");
    }
}

#[test]
fn deep_nesting_and_entity_tricks_are_refused_without_crashing() {
    let deep = format!(
        "<w:document xmlns:w=\"x\"><w:body>{}{}</w:body></w:document>",
        "<a>".repeat(50_000),
        "</a>".repeat(50_000)
    );
    let z = with_part(
        &fixture("word-minimal.docx"),
        "word/document.xml",
        deep.as_bytes(),
    );
    assert!(matches!(DocxFile::open(&z), Err(OoxmlError::TooBig(_))));
    let laughs = "<?xml version=\"1.0\"?><!DOCTYPE lolz [<!ENTITY lol \"lol\"><!ENTITY lol2 \"&lol;&lol;&lol;&lol;\">]><w:document xmlns:w=\"x\"><w:body><w:p><w:r><w:t>&lol2;</w:t></w:r></w:p></w:body></w:document>";
    let z = with_part(
        &fixture("word-minimal.docx"),
        "word/document.xml",
        laughs.as_bytes(),
    );
    assert!(matches!(DocxFile::open(&z), Err(OoxmlError::Refused(_))));
    for bad in [
        "<w:document",
        "<a><b></a>",
        "",
        "not xml",
        "<a/><b/>",
        "\u{feff}",
        "<a x='1' x='2'/>",
    ] {
        assert!(Xml::parse(bad.as_bytes()).is_err(), "{bad:?}");
    }
}

#[test]
fn xml_comes_back_as_it_went_in() {
    let src = "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<a:root xmlns:a=\"urn:x\" xmlns:b=\"urn:y\" b:attr=\"1 &amp; 2 &lt; &#10;\">\n  <!-- note -->\n  <a:x>text &amp; more &#x41; <![CDATA[<raw & data>]]></a:x>\n  <?pi data?>\n  <a:empty/>\n  <a:e2></a:e2>\n  <b:y p=\"q\" r=\"s\">  keep  spaces  </b:y>\n</a:root>\n";
    let x = Xml::parse(src.as_bytes()).unwrap();
    assert_eq!(String::from_utf8(x.to_bytes()).unwrap(), src);
    // Single quotes become double quotes and mean the same.
    let x = Xml::parse(b"<a b='say \"hi\"'/>").unwrap();
    let out = String::from_utf8(x.to_bytes()).unwrap();
    assert_eq!(out, "<a b=\"say &quot;hi&quot;\"/>");
    assert_eq!(
        Xml::parse(out.as_bytes())
            .unwrap()
            .root()
            .unwrap()
            .attr("b")
            .as_deref(),
        Some("say \"hi\"")
    );
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn mutate(rng: &mut Rng, mut b: Vec<u8>) -> Vec<u8> {
    match rng.below(5) {
        0 => {
            for _ in 0..1 + rng.below(8) {
                if !b.is_empty() {
                    let i = rng.below(b.len());
                    b[i] = rng.next() as u8;
                }
            }
        }
        1 => b.truncate(rng.below(b.len().max(1))),
        2 => {
            if b.len() > 2 {
                let i = rng.below(b.len() - 1);
                let n = rng.below(b.len() - i).min(64);
                b.drain(i..i + n);
            }
        }
        3 => {
            let junk: [&[u8]; 8] = [
                b"<",
                b"&",
                b"</w:p>",
                b"<w:t>",
                b"\"",
                b"]]>",
                b"<!--",
                b"&#xFFFFFF;",
            ];
            let i = rng.below(b.len() + 1);
            let j = junk[rng.below(junk.len())];
            b.splice(i..i, j.iter().copied());
        }
        _ => {
            if b.len() > 4 {
                let (i, j) = (rng.below(b.len()), rng.below(b.len()));
                b.swap(i, j);
            }
        }
    }
    b
}

fn exercise(bytes: &[u8]) {
    if let Ok(mut f) = DocxFile::open(bytes) {
        let _ = f.info();
        if let Ok((d, _)) = f.view() {
            let n = d.blocks.len();
            let _ = f.apply_ops(&[
                DocOp::InsertText {
                    block: 0,
                    part: Part::Whole,
                    offset: 1,
                    text: "x".into(),
                },
                DocOp::ReplaceRange {
                    range: Range {
                        block: n / 2,
                        part: Part::Whole,
                        start: 0,
                        end: 2,
                    },
                    text: "yy".into(),
                },
                DocOp::FormatRange {
                    range: Range {
                        block: 0,
                        part: Part::Whole,
                        start: 0,
                        end: 3,
                    },
                    format: RunFormat {
                        bold: Some(true),
                        ..RunFormat::default()
                    },
                },
                DocOp::SetHeading { block: 0, level: 2 },
                DocOp::InsertTableRow {
                    block: 0,
                    at: 1,
                    cells: vec!["a".into()],
                },
                DocOp::DeleteBlock {
                    block: n.saturating_sub(1),
                },
            ]);
            let mut new = d.clone();
            new.blocks.reverse();
            let _ = f.apply_view(&d, &new);
        }
        let _ = f.save();
    }
    if let Ok(mut f) = XlsxFile::open(bytes) {
        let _ = f.info();
        if let Ok(wb) = f.view() {
            let name = wb.sheets[0].name.clone();
            let _ = f.apply_ops(
                &[
                    SheetOp::SetCells {
                        sheet: name.clone(),
                        cells: vec![("B2".into(), "5".into()), ("C3".into(), "=B2*2".into())],
                    },
                    SheetOp::AddColumn {
                        sheet: name.clone(),
                        header: "h".into(),
                        fill: ColumnFill::Formula("=A{row}".into()),
                    },
                    SheetOp::SetFormat {
                        sheet: name.clone(),
                        cell: "A1".into(),
                        fmt: Some(pikko_doc::NumFmt::Date),
                        bold: Some(true),
                    },
                    SheetOp::SetColumnWidth {
                        sheet: name.clone(),
                        col: 2,
                        width: 9,
                    },
                    SheetOp::RenameSheet {
                        from: name,
                        to: "Renamed".into(),
                    },
                ],
                20_000,
            );
        }
        let _ = f.save();
    }
}

#[test]
fn damaged_files_never_panic() {
    let names = [
        "word-report.docx",
        "word-minimal.docx",
        "word-prefix.docx",
        "excel-budget.xlsx",
        "excel-minimal.xlsx",
        "macro.docm",
        "macro.xlsm",
        "encrypted.docx",
    ];
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let rounds: usize = std::env::var("PIKKO_FUZZ_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1500);
    for round in 0..rounds {
        let name = names[rng.below(names.len())];
        let original = fixture(name);
        let bytes = if rng.below(3) == 0 || name == "encrypted.docx" {
            // A damaged zip.
            mutate(&mut rng, original)
        } else {
            // A good zip holding a damaged part: the interesting case.
            let ps = parts(&original);
            let keys: Vec<&String> = ps
                .keys()
                .filter(|k| k.ends_with(".xml") || k.ends_with(".rels"))
                .collect();
            if keys.is_empty() {
                original
            } else {
                let k = keys[rng.below(keys.len())].clone();
                let m = mutate(&mut rng, ps[&k].clone());
                with_part(&original, &k, &m)
            }
        };
        if catch_unwind(AssertUnwindSafe(|| exercise(&bytes))).is_err() {
            let p = std::env::temp_dir().join(format!("pikko-ooxml-fuzz-{round}.bin"));
            let _ = std::fs::write(&p, &bytes);
            panic!(
                "round {round} on {name} panicked; the input is in {}",
                p.display()
            );
        }
    }
}

#[test]
fn random_bytes_never_panic() {
    let mut rng = Rng(12345);
    for _ in 0..500 {
        let n = rng.below(2000);
        let mut b: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
        if rng.below(2) == 0 && b.len() > 4 {
            b[..4].copy_from_slice(b"PK\x03\x04");
        }
        assert!(catch_unwind(AssertUnwindSafe(|| exercise(&b))).is_ok());
    }
}
