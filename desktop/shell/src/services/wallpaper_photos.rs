//! The photos Settings keeps for the wallpaper, as the shell reads them.
//!
//! They live in `~/.local/share/pikko/wallpapers/<sha256>.jpg` (Settings,
//! Appearance, copies and names them). The shell reads only names of that
//! shape ([`is_photo_name`]) that are plain files in that folder, so a
//! setting can never make it read some other path. A photo is decoded
//! straight to the size the screen needs, drawn once, and freed: only the
//! finished pixels stay (the wallpaper surface keeps them, as for a
//! bundled picture).

use std::path::PathBuf;

use gtk4::gdk::prelude::GdkCairoContextExt;
use gtk4::gdk_pixbuf::Pixbuf;
use gtk4::{cairo, glib};
use pikko_syscore::wallpaper::{MAX_PHOTO_PIXELS, is_photo_name, list_photos};

/// The folder the photos are in.
pub fn dir() -> PathBuf {
    glib::user_data_dir().join("pikko").join("wallpapers")
}

/// The kept photos' names, in name order (the slideshow's order).
pub fn list() -> Vec<String> {
    list_photos(&dir())
}

/// The file behind `name`: only a host-issued name, only a plain file (a
/// link is not followed).
pub fn path_of(name: &str) -> Option<PathBuf> {
    if !is_photo_name(name) {
        return None;
    }
    let path = dir().join(name);
    std::fs::symlink_metadata(&path)
        .ok()?
        .is_file()
        .then_some(path)
}

/// Draws photo `name` into `w`x`h` pixels, scaled to cover and centred (the
/// edges that don't fit are cut), and returns the premultiplied BGRA pixels
/// and their row stride. `None` when the photo is missing, is not a plain
/// kept photo, is over 40 megapixels or can't be read.
pub fn render_cover(name: &str, w: u32, h: u32) -> Option<(glib::Bytes, usize)> {
    let path = path_of(name)?;
    let (_, pw, ph) = Pixbuf::file_info(&path)?;
    let (pw, ph) = (u32::try_from(pw).ok()?, u32::try_from(ph).ok()?);
    if pw == 0 || ph == 0 || u64::from(pw) * u64::from(ph) > MAX_PHOTO_PIXELS {
        return None;
    }
    let scale = (f64::from(w) / f64::from(pw)).max(f64::from(h) / f64::from(ph));
    let (tw, th) = (
        (f64::from(pw) * scale).ceil().max(1.0),
        (f64::from(ph) * scale).ceil().max(1.0),
    );
    // Decoded at the size it is shown, not at the file's.
    let pixbuf = Pixbuf::from_file_at_scale(&path, tw as i32, th as i32, false).ok()?;

    let surface = cairo::ImageSurface::create(
        cairo::Format::ARgb32,
        i32::try_from(w).ok()?,
        i32::try_from(h).ok()?,
    )
    .ok()?;
    {
        let cr = cairo::Context::new(&surface).ok()?;
        cr.set_source_pixbuf(
            &pixbuf,
            (f64::from(w) - f64::from(pixbuf.width())) / 2.0,
            (f64::from(h) - f64::from(pixbuf.height())) / 2.0,
        );
        cr.paint().ok()?;
    }
    drop(pixbuf);
    surface.flush();
    let stride = usize::try_from(surface.stride()).ok()?;
    let data = surface.take_data().ok()?;
    Some((glib::Bytes::from_owned(data), stride))
}
