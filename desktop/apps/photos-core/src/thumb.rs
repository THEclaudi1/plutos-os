use crate::{Error, MAX_PIXELS, Result};
use image::{DynamicImage, ImageReader, Limits};
use std::io::BufReader;
use std::path::Path;

pub(crate) fn is_heif(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("heic") | Some("heif")
    )
}

fn reader(path: &Path) -> Result<ImageReader<BufReader<std::fs::File>>> {
    let f = std::fs::File::open(path)?;
    Ok(ImageReader::new(BufReader::new(f)).with_guessed_format()?)
}

/// Pixel size from the header only, no decoding.
pub(crate) fn dimensions(path: &Path) -> Result<(u32, u32)> {
    if is_heif(path) {
        return heif::dimensions(path);
    }
    Ok(reader(path)?.into_dimensions()?)
}

/// Full decode, refusing anything over the pixel cap before any pixels are allocated.
pub(crate) fn decode(path: &Path) -> Result<DynamicImage> {
    let (w, h) = dimensions(path)?;
    if w == 0 || h == 0 || (w as u64) * (h as u64) > MAX_PIXELS {
        return Err(Error::TooLarge(w, h));
    }
    if is_heif(path) {
        return heif::decode(path);
    }
    let mut r = reader(path)?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(w);
    limits.max_image_height = Some(h);
    limits.max_alloc = Some(MAX_PIXELS * 4 + (64 << 20));
    r.limits(limits);
    Ok(r.decode()?)
}

#[cfg(feature = "heic")]
mod heif {
    use super::*;
    use image::RgbImage;
    use libheif_rs::{ColorSpace, HeifContext, LibHeif, RgbChroma};

    pub fn dimensions(path: &Path) -> Result<(u32, u32)> {
        let ctx = HeifContext::read_from_file(path.to_str().ok_or(Error::Unsupported)?)
            .map_err(|_| Error::Unsupported)?;
        let h = ctx.primary_image_handle().map_err(|_| Error::Unsupported)?;
        Ok((h.width(), h.height()))
    }

    pub fn decode(path: &Path) -> Result<DynamicImage> {
        let ctx = HeifContext::read_from_file(path.to_str().ok_or(Error::Unsupported)?)
            .map_err(|_| Error::Unsupported)?;
        let handle = ctx.primary_image_handle().map_err(|_| Error::Unsupported)?;
        let img = LibHeif::new()
            .decode(&handle, ColorSpace::Rgb(RgbChroma::Rgb), None)
            .map_err(|_| Error::Unsupported)?;
        let plane = img.planes().interleaved.ok_or(Error::Unsupported)?;
        let (w, h) = (plane.width, plane.height);
        let mut buf = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h as usize {
            let row = &plane.data[y * plane.stride..y * plane.stride + w as usize * 3];
            buf.extend_from_slice(row);
        }
        RgbImage::from_raw(w, h, buf)
            .map(DynamicImage::ImageRgb8)
            .ok_or(Error::Unsupported)
    }
}

#[cfg(not(feature = "heic"))]
mod heif {
    use super::*;
    // Without the `heic` feature HEIC files are simply not photos here (the only thing disabled).
    pub fn dimensions(_: &Path) -> Result<(u32, u32)> {
        Err(Error::Unsupported)
    }
    pub fn decode(_: &Path) -> Result<DynamicImage> {
        Err(Error::Unsupported)
    }
}

/// Write a JPEG whose long edge is `edge` (never enlarged), honouring EXIF orientation.
/// Atomic: written to a temp file next to `out`, then renamed.
pub fn thumbnail(src: &Path, edge: u32, out: &Path) -> Result<()> {
    let mut img = decode(src)?;
    // libheif has already applied a HEIF file's irot/imir; applying EXIF too would turn it twice
    if !is_heif(src) {
        let orientation =
            image::metadata::Orientation::from_exif(crate::exif::read_exif(src).orientation)
                .unwrap_or(image::metadata::Orientation::NoTransforms);
        img.apply_orientation(orientation);
    }
    let edge = edge.max(1);
    if img.width().max(img.height()) > edge {
        img = img.resize(edge, edge, image::imageops::FilterType::Triangle);
    }
    let rgb = img.to_rgb8();
    let dir = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        out.file_name().and_then(|n| n.to_str()).unwrap_or("thumb"),
        std::process::id()
    ));
    let res = (|| -> Result<()> {
        let f = std::fs::File::create(&tmp)?;
        let mut w = std::io::BufWriter::new(f);
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut w, 80).encode_image(&rgb)?;
        use std::io::Write;
        w.flush()?;
        w.get_ref().sync_all()?;
        std::fs::rename(&tmp, out)?;
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}
