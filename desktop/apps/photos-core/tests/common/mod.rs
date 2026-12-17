#![allow(dead_code)]
use image::{ImageEncoder, RgbImage, codecs::jpeg::JpegEncoder};
use std::path::Path;

pub fn jpeg_bytes(w: u32, h: u32) -> Vec<u8> {
    let img = RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x * 7 % 256) as u8, (y * 5 % 256) as u8, 90])
    });
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 85)
        .write_image(img.as_raw(), w, h, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

pub fn png_bytes(w: u32, h: u32) -> Vec<u8> {
    let img = RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x % 256) as u8, (y % 256) as u8, 10])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// What to put in the hand-built EXIF block.
#[derive(Default, Clone)]
pub struct Exif {
    pub orientation: Option<u16>,
    pub date: Option<&'static str>, // "YYYY:MM:DD HH:MM:SS"
    pub gps: Option<(f64, f64)>,    // absolute degrees, north/east
    pub garbage: bool,
}

fn rat(out: &mut Vec<u8>, v: f64) {
    // degrees, minutes, seconds as three rationals
    let d = v.floor();
    let m = ((v - d) * 60.0).floor();
    let s = ((v - d) * 60.0 - m) * 60.0;
    for (n, den) in [(d as u32, 1u32), (m as u32, 1), ((s * 100.0) as u32, 100)] {
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&den.to_le_bytes());
    }
}

fn entry(out: &mut Vec<u8>, tag: u16, ty: u16, count: u32, val: [u8; 4]) {
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&ty.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&val);
}

/// A little-endian TIFF block: IFD0 (orientation, ExifIFD ptr, GPS ptr), Exif IFD (date), GPS IFD.
pub fn exif_tiff(e: &Exif) -> Vec<u8> {
    let mut t = b"II*\0".to_vec();
    t.extend_from_slice(&8u32.to_le_bytes());
    let mut n0 = 0u16;
    if e.orientation.is_some() {
        n0 += 1;
    }
    if e.date.is_some() {
        n0 += 1;
    }
    if e.gps.is_some() {
        n0 += 1;
    }
    if e.garbage {
        n0 += 1;
    }
    let ifd0_len = 2 + n0 as usize * 12 + 4;
    let exif_off = 8 + ifd0_len;
    let exif_len = if e.date.is_some() { 2 + 12 + 4 + 20 } else { 0 };
    let gps_off = exif_off + exif_len;
    t.extend_from_slice(&n0.to_le_bytes());
    // entries must be sorted by tag
    if let Some(o) = e.orientation {
        let mut v = [0u8; 4];
        v[..2].copy_from_slice(&o.to_le_bytes());
        entry(&mut t, 0x0112, 3, 1, v);
    }
    if e.garbage {
        // an ASCII tag whose offset points far outside the block
        entry(&mut t, 0x010E, 2, 400, 0x00FF_FFF0u32.to_le_bytes());
    }
    if e.date.is_some() {
        entry(&mut t, 0x8769, 4, 1, (exif_off as u32).to_le_bytes());
    }
    if e.gps.is_some() {
        entry(&mut t, 0x8825, 4, 1, (gps_off as u32).to_le_bytes());
    }
    t.extend_from_slice(&0u32.to_le_bytes());
    if let Some(d) = e.date {
        t.extend_from_slice(&1u16.to_le_bytes());
        entry(
            &mut t,
            0x9003,
            2,
            20,
            ((exif_off + 2 + 12 + 4) as u32).to_le_bytes(),
        );
        t.extend_from_slice(&0u32.to_le_bytes());
        t.extend_from_slice(d.as_bytes());
        t.push(0);
    }
    if let Some((lat, lon)) = e.gps {
        let data_off = gps_off + 2 + 4 * 12 + 4;
        t.extend_from_slice(&4u16.to_le_bytes());
        entry(&mut t, 1, 2, 2, *b"N\0\0\0");
        entry(&mut t, 2, 5, 3, (data_off as u32).to_le_bytes());
        entry(&mut t, 3, 2, 2, *b"E\0\0\0");
        entry(&mut t, 4, 5, 3, ((data_off + 24) as u32).to_le_bytes());
        t.extend_from_slice(&0u32.to_le_bytes());
        rat(&mut t, lat);
        rat(&mut t, lon);
    }
    t
}

/// Insert an APP1 EXIF segment right after the SOI marker.
pub fn with_exif(jpeg: &[u8], e: &Exif) -> Vec<u8> {
    let tiff = exif_tiff(e);
    let mut seg = b"Exif\0\0".to_vec();
    seg.extend_from_slice(&tiff);
    let mut out = jpeg[..2].to_vec();
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&((seg.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(&seg);
    out.extend_from_slice(&jpeg[2..]);
    out
}

pub fn write(dir: &Path, rel: &str, bytes: &[u8]) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

pub fn set_mtime(path: &Path, unix: i64) {
    let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(unix as u64);
    let f = std::fs::File::options().write(true).open(path).unwrap();
    f.set_modified(t).unwrap();
}

/// A PNG whose header claims w x h but carries no usable pixel data.
pub fn png_header_only(w: u32, h: u32) -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    v.extend_from_slice(&13u32.to_be_bytes());
    v.extend_from_slice(b"IHDR");
    v.extend_from_slice(&ihdr);
    v.extend_from_slice(&crc(b"IHDR", &ihdr).to_be_bytes());
    v
}

fn crc(kind: &[u8], data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in kind.iter().chain(data) {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}
