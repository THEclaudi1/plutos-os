#![allow(dead_code)]
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

pub fn fixture(name: &str) -> Vec<u8> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("fixture {name}: {e}"))
}

pub fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).expect("a zip");
    let mut out = BTreeMap::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).expect("entry");
        let mut b = Vec::new();
        f.read_to_end(&mut b).expect("read");
        out.insert(f.name().to_string(), b);
    }
    out
}

/// The names of the parts whose content differs, or that were added or removed.
pub fn changed_parts(a: &[u8], b: &[u8]) -> Vec<String> {
    let (pa, pb) = (parts(a), parts(b));
    let mut out = Vec::new();
    for (k, v) in &pa {
        if pb.get(k) != Some(v) {
            out.push(k.clone());
        }
    }
    for k in pb.keys() {
        if !pa.contains_key(k) {
            out.push(k.clone());
        }
    }
    out.sort();
    out
}

pub fn text(b: &[u8], part: &str) -> String {
    String::from_utf8(
        parts(b)
            .remove(part)
            .unwrap_or_else(|| panic!("no part {part}")),
    )
    .expect("utf8")
}

/// Rebuild a zip with one part's bytes replaced.
pub fn with_part(bytes: &[u8], name: &str, data: &[u8]) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).expect("a zip");
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..z.len() {
        let mut f = z.by_index(i).expect("entry");
        let n = f.name().to_string();
        w.start_file(n.clone(), zip::write::SimpleFileOptions::default())
            .expect("start");
        if n == name {
            w.write_all(data).expect("write");
        } else {
            let mut b = Vec::new();
            f.read_to_end(&mut b).expect("read");
            w.write_all(&b).expect("write");
        }
    }
    w.finish().expect("finish").into_inner()
}
