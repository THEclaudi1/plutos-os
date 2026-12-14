#![allow(dead_code)]
use pikko_music_core::{Library, Track};
use std::path::Path;
use std::sync::atomic::AtomicBool;

fn frame(id: &str, text: &str) -> Vec<u8> {
    let mut body = vec![1u8, 0xFF, 0xFE];
    for u in text.encode_utf16() {
        body.extend_from_slice(&u.to_le_bytes());
    }
    let mut f = id.as_bytes().to_vec();
    f.extend_from_slice(&(body.len() as u32).to_be_bytes());
    f.extend_from_slice(&[0, 0]);
    f.extend(body);
    f
}

/// A tiny valid MP3 (five silent MPEG-1 Layer III frames) with an ID3v2.3 tag.
pub fn mp3_bytes(tags: &[(&str, &str)]) -> Vec<u8> {
    let frames: Vec<u8> = tags.iter().flat_map(|(k, v)| frame(k, v)).collect();
    let n = frames.len();
    let mut out = b"ID3\x03\x00\x00".to_vec();
    out.extend_from_slice(&[
        ((n >> 21) & 0x7F) as u8,
        ((n >> 14) & 0x7F) as u8,
        ((n >> 7) & 0x7F) as u8,
        (n & 0x7F) as u8,
    ]);
    out.extend(frames);
    for _ in 0..5 {
        let mut fr = vec![0xFF, 0xFB, 0x90, 0x00];
        fr.resize(417, 0);
        out.extend(fr);
    }
    out
}

pub fn write_mp3(dir: &Path, name: &str, tags: &[(&str, &str)]) {
    std::fs::write(dir.join(name), mp3_bytes(tags)).unwrap();
}

pub fn scan(lib: &Library, root: &Path) -> pikko_music_core::ScanReport {
    lib.scan(root, &AtomicBool::new(false), &mut |_| {})
}

pub fn track(rel: &str, title: &str) -> Track {
    Track {
        id: 0,
        rel_path: rel.into(),
        title: title.into(),
        artist: String::new(),
        album: String::new(),
        genre: String::new(),
        year: None,
        bpm: None,
        duration_s: 180,
        added_unix: 0,
        plays: 0,
    }
}
