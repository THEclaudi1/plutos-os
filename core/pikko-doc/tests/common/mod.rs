#![allow(dead_code)]
use pikko_doc::*;
use std::collections::BTreeMap;

/// A tiny PNG header with the given size; enough for sniffing and size checks.
pub fn png(w: u32, h: u32) -> Vec<u8> {
    let mut v = vec![
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R',
    ];
    v.extend_from_slice(&w.to_be_bytes());
    v.extend_from_slice(&h.to_be_bytes());
    v.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    v
}

pub fn jpeg(w: u16, h: u16) -> Vec<u8> {
    let mut v = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xC0, 0, 11, 8];
    v.extend_from_slice(&h.to_be_bytes());
    v.extend_from_slice(&w.to_be_bytes());
    v.extend_from_slice(&[1, 1, 0x11, 0]);
    v
}

pub fn run(text: &str) -> Run {
    Run::plain(text)
}

pub fn doc(blocks: Vec<Block>) -> Container {
    Container {
        kind: Kind::Doc,
        body: Body::Doc(Document {
            format_version: FORMAT_VERSION,
            title: "T".into(),
            page: Page::A4,
            blocks,
        }),
        assets: BTreeMap::new(),
    }
}

pub fn book(inputs: &[&str]) -> Container {
    let cells = inputs
        .iter()
        .enumerate()
        .map(|(i, s)| CellEntry {
            row: i as u32,
            col: 0,
            input: s.to_string(),
            fmt: NumFmt::General,
            bold: false,
        })
        .collect();
    Container {
        kind: Kind::Sheet,
        body: Body::Sheet(Workbook {
            format_version: FORMAT_VERSION,
            title: "B".into(),
            sheets: vec![Sheet {
                name: "Sheet1".into(),
                col_widths: vec![80],
                cells,
                charts: vec![],
            }],
        }),
        assets: BTreeMap::new(),
    }
}

pub fn deck(slides: Vec<Slide>) -> Container {
    Container {
        kind: Kind::Deck,
        body: Body::Deck(Deck {
            format_version: FORMAT_VERSION,
            title: "D".into(),
            theme: Theme::Pikko,
            slides,
        }),
        assets: BTreeMap::new(),
    }
}

pub fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut out = std::io::Cursor::new(Vec::new());
    let mut w = zip::ZipWriter::new(&mut out);
    let o = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (n, b) in entries {
        w.start_file(*n, o).unwrap();
        w.write_all(b).unwrap();
    }
    w.finish().unwrap();
    out.into_inner()
}
