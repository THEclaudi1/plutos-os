use crate::{Error, Result};
use image::{RgbImage, codecs::jpeg::JpegEncoder};
use std::io::Write;
use std::path::Path;

pub const MAX_PAGES: usize = 50;
const A4_W: u32 = 595;
const A4_H: u32 = 842;
const QUALITY: u8 = 80;

/// One A4 page per image (scaled to fit, centred), JPEG-compressed. Atomic write.
pub fn pages_to_pdf(pages: &[RgbImage], out: &Path) -> Result<()> {
    if pages.is_empty() {
        return Err(Error::Empty);
    }
    if pages.len() > MAX_PAGES {
        return Err(Error::TooManyPages(pages.len()));
    }
    let n = pages.len();
    // Object numbering: 1 catalog, 2 pages, then per page: page, content, image.
    let mut buf: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets: Vec<usize> = Vec::new();
    let mut obj = |buf: &mut Vec<u8>, body: &[u8]| {
        offsets.push(buf.len());
        let id = offsets.len();
        buf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        buf.extend_from_slice(body);
        buf.extend_from_slice(b"\nendobj\n");
    };
    obj(&mut buf, b"<< /Type /Catalog /Pages 2 0 R >>");
    let kids: String = (0..n)
        .map(|i| format!("{} 0 R", 3 + i * 3))
        .collect::<Vec<_>>()
        .join(" ");
    obj(
        &mut buf,
        format!("<< /Type /Pages /Kids [{kids}] /Count {n} >>").as_bytes(),
    );
    for (i, img) in pages.iter().enumerate() {
        let base = 3 + i * 3;
        let mut jpg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpg, QUALITY).encode_image(img)?;
        let (iw, ih) = (img.width() as f64, img.height() as f64);
        let s = (A4_W as f64 / iw).min(A4_H as f64 / ih);
        let (dw, dh) = (iw * s, ih * s);
        let (dx, dy) = ((A4_W as f64 - dw) / 2.0, (A4_H as f64 - dh) / 2.0);
        obj(
            &mut buf,
            format!(
                "<< /Type /Page\n/Parent 2 0 R /MediaBox [0 0 {A4_W} {A4_H}] /Resources << /XObject << /Im0 {} 0 R >> >> /Contents {} 0 R >>",
                base + 2,
                base + 1
            )
            .as_bytes(),
        );
        let content = format!("q {dw:.2} 0 0 {dh:.2} {dx:.2} {dy:.2} cm /Im0 Do Q");
        obj(
            &mut buf,
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            )
            .as_bytes(),
        );
        let mut body = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            img.width(),
            img.height(),
            jpg.len()
        )
        .into_bytes();
        body.extend_from_slice(&jpg);
        body.extend_from_slice(b"\nendstream");
        obj(&mut buf, &body);
    }
    let xref = buf.len();
    buf.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes(),
    );
    for o in &offsets {
        buf.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    buf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            offsets.len() + 1
        )
        .as_bytes(),
    );

    let dir = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        out.file_name().and_then(|s| s.to_str()).unwrap_or("scan"),
        std::process::id()
    ));
    let res = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&buf)?;
        f.sync_all()?;
        std::fs::rename(&tmp, out)
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}
