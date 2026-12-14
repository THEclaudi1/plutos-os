use pikko_doc::{Kind, load};
use std::path::PathBuf;

fn corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../corpus")
}

#[test]
fn thirty_samples_ten_of_each_kind() {
    let s = pikko_fidelity_gen::build();
    assert_eq!(s.len(), 30);
    for (kind, prefix) in [
        (Kind::Doc, "doc-"),
        (Kind::Sheet, "sheet-"),
        (Kind::Deck, "deck-"),
    ] {
        let ids: Vec<_> = s
            .iter()
            .filter(|x| x.kind == kind)
            .map(|x| x.id.clone())
            .collect();
        assert_eq!(ids.len(), 10);
        assert!(ids.iter().all(|i| i.starts_with(prefix)));
    }
}

#[test]
fn every_sample_loads_back_and_validates() {
    for s in pikko_fidelity_gen::build() {
        let c = load(&s.bytes).unwrap_or_else(|e| panic!("{}: {e}", s.id));
        assert_eq!(c, s.container, "{}", s.id);
    }
}

#[test]
fn the_required_cases_are_present() {
    let s = pikko_fidelity_gen::build();
    let text = |id: &str| {
        pikko_fidelity_gen::canon_lines(&s.iter().find(|x| x.id == id).unwrap().container.body)
            .join("\n")
    };
    assert!(text("doc-08").contains("வணக்கம்"), "Tamil letter");
    assert!(text("doc-09").contains("सूचना"), "Hindi notice");
    assert!(text("sheet-08").contains("மாணவர் பெயர்"), "Tamil headers");
    assert!(text("deck-06").contains("நிகழ்ச்சி நிரல்"), "Tamil deck");
    let slides = |id: &str| match &s.iter().find(|x| x.id == id).unwrap().container.body {
        pikko_doc::Body::Deck(d) => d.slides.len(),
        _ => 0,
    };
    assert_eq!(slides("deck-07"), 40);
    assert_eq!(slides("deck-10"), 1);
    let cells = |id: &str| match &s.iter().find(|x| x.id == id).unwrap().container.body {
        pikko_doc::Body::Sheet(w) => w.sheets[0].cells.len(),
        _ => 0,
    };
    assert!(cells("sheet-09") >= 5000 * 5);
}

#[test]
fn probes_are_at_most_twenty_and_appear_in_the_text() {
    for s in pikko_fidelity_gen::build() {
        let text = pikko_fidelity_gen::canon_lines(&s.container.body).join("\n");
        let m: serde_json::Value =
            serde_json::from_str(&pikko_fidelity_gen::manifest(std::slice::from_ref(&s))).unwrap();
        let probes = m[0]["expect"]["text_probes"].as_array().unwrap();
        assert!(probes.len() <= 20, "{}", s.id);
        assert!(!probes.is_empty(), "{}", s.id);
        for p in probes {
            assert!(text.contains(p.as_str().unwrap()), "{}: {p}", s.id);
        }
    }
}

#[test]
fn committed_corpus_matches_the_generator() {
    let dir = corpus_dir();
    let samples = pikko_fidelity_gen::build();
    for s in &samples {
        let on_disk =
            std::fs::read(dir.join(&s.file)).unwrap_or_else(|_| panic!("missing {}", s.file));
        // The entries' names and uncompressed bytes: deflate's output differs
        // between compression backends (miniz_oxide, zlib) for the same input.
        assert_eq!(
            entries(&on_disk),
            entries(&s.bytes),
            "{} is stale: run cargo run -p pikko-fidelity-gen -- core/fidelity/corpus",
            s.file
        );
    }
    let manifest = std::fs::read_to_string(dir.join("manifest.json")).unwrap();
    assert_eq!(manifest, pikko_fidelity_gen::manifest(&samples));
}

/// A zip's entries in order, as (name, uncompressed bytes), read from the local
/// file headers (the generator writes sizes there, stored or deflated).
fn entries(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
    use std::io::Read;
    let u16_at = |i: usize| u16::from_le_bytes([zip[i], zip[i + 1]]) as usize;
    let u32_at =
        |i: usize| u32::from_le_bytes([zip[i], zip[i + 1], zip[i + 2], zip[i + 3]]) as usize;
    let mut out = Vec::new();
    let mut i = 0;
    while i + 30 <= zip.len() && zip[i..i + 4] == [0x50, 0x4b, 0x03, 0x04] {
        assert_eq!(
            u16_at(i + 6) & 0x08,
            0,
            "a data descriptor: sizes not in the header"
        );
        let method = u16_at(i + 8);
        let size = u32_at(i + 18);
        let (name_len, extra_len) = (u16_at(i + 26), u16_at(i + 28));
        let name = String::from_utf8_lossy(&zip[i + 30..i + 30 + name_len]).into_owned();
        let start = i + 30 + name_len + extra_len;
        let data = &zip[start..start + size];
        let bytes = match method {
            0 => data.to_vec(),
            8 => {
                let mut v = Vec::new();
                flate2::read::DeflateDecoder::new(data)
                    .read_to_end(&mut v)
                    .unwrap();
                v
            }
            m => panic!("{name}: compression method {m}"),
        };
        out.push((name, bytes));
        i = start + size;
    }
    assert!(!out.is_empty(), "not a zip");
    out
}
