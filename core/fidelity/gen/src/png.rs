//! A tiny deterministic PNG writer for the corpus pictures (flat bands and a diagonal).

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut h = crc32fast::Hasher::new();
    h.update(kind);
    h.update(data);
    out.extend_from_slice(&h.finalize().to_be_bytes());
}

/// An RGB picture of `w` by `h` pixels, coloured from `seed`.
pub fn picture(seed: u8, w: u32, h: u32) -> Vec<u8> {
    let base = [
        (seed as u32 * 53 + 40) % 200 + 30,
        (seed as u32 * 97 + 90) % 200 + 30,
        (seed as u32 * 29 + 150) % 200 + 30,
    ];
    let mut raw = Vec::with_capacity(((w * 3 + 1) * h) as usize);
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            let band = ((y * 6 / h) * 18) as i32;
            let diag = (x + y) % 40 < 4;
            for c in base {
                let v = if diag {
                    255
                } else {
                    (c as i32 + band).min(255)
                };
                raw.push(v as u8);
            }
        }
    }
    // miniz_oxide itself, level 9: the same bytes whatever backend flate2 has.
    let idat = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 9);
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &idat);
    chunk(&mut out, b"IEND", &[]);
    out
}
