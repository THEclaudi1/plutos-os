//! The fidelity corpus (30 samples, `core/fidelity/corpus`) exported to Word and Excel by this
//! crate, then opened, edited and saved by `pikko-ooxml`. The exporter's output is a realistic
//! set of valid files, and what comes back must be what went in.

use pikko_doc::{Block, Body, Container, Kind, Workbook, load};
use pikko_export::{ExportOptions, Format, export};
use pikko_ooxml::ops::normalize_blocks;
use pikko_ooxml::{ColumnFill, DocOp, DocxFile, Part, Range, SheetOp, XlsxFile, apply_doc_ops};
use std::path::PathBuf;

const TODAY: i32 = 20_800;

/// The exporter makes the first rows of a table bold in the file; read back, they are bold runs.
fn header_bold(blocks: &[Block]) -> Vec<Block> {
    let mut out = blocks.to_vec();
    for b in &mut out {
        if let Block::Table { header_rows, rows } = b {
            for row in rows.iter_mut().take(*header_rows as usize) {
                for cell in row {
                    for r in cell {
                        r.bold = true;
                    }
                }
            }
        }
    }
    out
}

fn runs_of(b: &mut Block) -> Vec<&mut pikko_doc::Run> {
    match b {
        Block::Heading { runs, .. } | Block::Paragraph { runs, .. } => runs.iter_mut().collect(),
        Block::List { items, .. } => items.iter_mut().flatten().collect(),
        Block::Table { rows, .. } => rows.iter_mut().flatten().flatten().collect(),
        _ => Vec::new(),
    }
}

fn corpus(ext: &str) -> Vec<(String, Container)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fidelity/corpus");
    let mut out = Vec::new();
    for e in std::fs::read_dir(&dir).expect("corpus") {
        let p = e.expect("entry").path();
        if p.extension().and_then(|x| x.to_str()) == Some(ext) {
            let c = load(&std::fs::read(&p).expect("read")).expect("loads");
            out.push((p.file_stem().unwrap().to_string_lossy().into_owned(), c));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(out.len(), 10, "ten {ext} samples");
    out
}

#[test]
fn exported_word_files_read_back_and_survive_an_edit() {
    for (name, c) in corpus("pikkodoc") {
        let Body::Doc(doc) = &c.body else { panic!() };
        let bytes =
            export(&c, Format::Docx, &ExportOptions { today_days: TODAY }).expect("exports");
        let mut f = DocxFile::open(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        // Opening and saving with no edit gives the same file.
        assert_eq!(f.save().unwrap(), bytes, "{name}");
        let (got, assets) = f.view().unwrap();
        // The exporter puts an empty paragraph between two tables (Word needs one); it is not
        // content, so empty paragraphs are left out on both sides.
        // The exporter writes an explicit size on runs in Indic scripts (and headings); read
        // back that is an explicit size, which the model does not have. Size is left out for
        // runs that are not plain ASCII, and for headings.
        let content = |v: Vec<Block>| -> Vec<Block> {
            v.into_iter()
                .filter(|b| {
                    !matches!(b, Block::Paragraph { runs, .. } if runs.iter().all(|r| r.text.is_empty()))
                })
                .map(|mut b| {
                    let heading = matches!(b, Block::Heading { .. });
                    for r in runs_of(&mut b) {
                        if heading || !r.text.is_ascii() {
                            r.size_pt = None;
                        }
                    }
                    b
                })
                .collect()
        };
        let (a, b) = (
            content(normalize_blocks(&got.blocks)),
            content(normalize_blocks(&header_bold(&doc.blocks))),
        );
        let kinds = |v: &[Block]| {
            v.iter()
                .map(|b| format!("{b:?}").chars().take(60).collect::<String>())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            a.len(),
            b.len(),
            "{name}: block count\n{:#?}\n{:#?}",
            kinds(&a),
            kinds(&b)
        );
        for (n, (x, y)) in a.iter().zip(&b).enumerate() {
            assert_eq!(x, y, "{name}: block {n} differs");
        }
        assert_eq!(
            assets.keys().collect::<Vec<_>>(),
            c.assets.keys().collect::<Vec<_>>(),
            "{name}: pictures"
        );
        // An edit to the first block with text changes it, and nothing else.
        let Some(i) = doc.blocks.iter().position(|b| matches!(b, Block::Paragraph { runs, .. } | Block::Heading { runs, .. } if runs.iter().any(|r| r.text.chars().count() > 3))) else {
            continue;
        };
        let ops = [
            DocOp::InsertText {
                block: i,
                part: Part::Whole,
                offset: 1,
                text: "EDIT".into(),
            },
            DocOp::FormatRange {
                range: Range {
                    block: i,
                    part: Part::Whole,
                    start: 0,
                    end: 3,
                },
                format: Default::default(),
            },
        ];
        let mut want = got.clone();
        let want_changes = apply_doc_ops(&mut want, &ops).unwrap();
        let changes = f.apply_ops(&ops).unwrap();
        assert_eq!(changes, want_changes, "{name}");
        let edited = f.save().unwrap();
        let mut again = DocxFile::open(&edited).unwrap();
        assert_eq!(
            again.view().unwrap().0.blocks,
            normalize_blocks(&want.blocks),
            "{name}"
        );
    }
}

/// The first thing that differs between two workbooks, in words (charts are kept in the file
/// but not read, so they are left out).
fn book_diff(a: &Workbook, b: &Workbook) -> Option<String> {
    if a.sheets.len() != b.sheets.len() {
        return Some(format!(
            "sheet count {} vs {}",
            a.sheets.len(),
            b.sheets.len()
        ));
    }
    for (x, y) in a.sheets.iter().zip(&b.sheets) {
        if x.name != y.name {
            return Some(format!("sheet name {:?} vs {:?}", x.name, y.name));
        }
        let (mut xc, mut yc) = (x.cells.clone(), y.cells.clone());
        xc.sort_by_key(|c| (c.row, c.col));
        yc.sort_by_key(|c| (c.row, c.col));
        // A number is a number: "0.30" and "0.3" are the same cell.
        for c in xc.iter_mut().chain(yc.iter_mut()) {
            if let Ok(n) = c.input.parse::<f64>() {
                c.input = format!("{n}");
            }
        }
        if xc != yc {
            for (c, d) in xc.iter().zip(&yc) {
                if c != d {
                    return Some(format!("{}: {c:?} vs {d:?}", x.name));
                }
            }
            return Some(format!(
                "{}: {} cells vs {}",
                x.name,
                x.cells.len(),
                y.cells.len()
            ));
        }
    }
    None
}

#[test]
fn exported_excel_files_read_back_and_survive_an_edit() {
    for (name, c) in corpus("pikkosheet") {
        let Body::Sheet(wb) = &c.body else { panic!() };
        assert_eq!(c.kind, Kind::Sheet);
        let bytes =
            export(&c, Format::Xlsx, &ExportOptions { today_days: TODAY }).expect("exports");
        let mut f = XlsxFile::open(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(f.save().unwrap(), bytes, "{name}");
        let got = f.view().unwrap();
        let d = book_diff(&got, wb);
        assert!(
            d.is_none(),
            "{name}: what was exported is what is read: {d:?}"
        );
        // Edit: a new cell, a new column, a rename. Same on the Plutos workbook.
        let first = wb.sheets[0].name.clone();
        let ops = vec![
            SheetOp::SetCells {
                sheet: first.clone(),
                cells: vec![("Z50".into(), "42".into())],
            },
            SheetOp::AddColumn {
                sheet: first.clone(),
                header: "Added".into(),
                fill: ColumnFill::Values(vec!["1".into(), "2".into()]),
            },
            SheetOp::RenameSheet {
                from: first.clone(),
                to: "Renamed".into(),
            },
        ];
        let mut want = got.clone();
        let want_changes = pikko_ooxml::apply_sheet_ops(&mut want, &ops, TODAY).unwrap();
        let changes = f.apply_ops(&ops, TODAY).unwrap();
        assert_eq!(changes, want_changes, "{name}");
        let mut again = XlsxFile::open(&f.save().unwrap()).unwrap();
        let d = book_diff(&again.view().unwrap(), &want);
        assert!(d.is_none(), "{name}: after the edit: {d:?}");
    }
}
