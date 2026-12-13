//! Settings' Appearance page: the photos kept for the wallpaper, and theme
//! packs. Everything else on the page (accent, text size, colour scheme, the
//! bundled wallpaper, slideshow minutes, desktop icons) is a plain `PrefsSet`.
//!
//! - **Photos** live in `~/.local/share/pikko/wallpapers/<sha256>.jpg`. A photo
//!   the person picks is decoded with gdk-pixbuf, refused above 40 megapixels
//!   (checked from the file's header, before anything is decoded), turned
//!   upright by its embedded orientation, scaled to at most 3840 px wide and
//!   saved again as a new JPEG: a copy, never a link, so the original can move
//!   or go. The name is the hash of the saved bytes. The page only ever holds
//!   those host-issued names; a name that is not of that shape is refused
//!   ([`pikko_syscore::wallpaper::is_photo_name`]) before it touches a path.
//! - **Theme packs** are parsed with `themepack::parse` (a closed set of
//!   fields, 16 KB at most, every value validated) and applied through
//!   [`Prefs::set`], all or none: if one setting is refused, the ones already
//!   applied are put back. A pack can name only one of the four bundled
//!   wallpapers, never a path or a photo.

use std::io::Write;
use std::path::{Path, PathBuf};

use gdk_pixbuf::{InterpType, Pixbuf};
use gio::glib;
use pikko_syscore::prefs::{PrefKey, PrefValue};
use pikko_syscore::schedule::SchemeMode;
use pikko_syscore::themepack::{self, ThemeError, ThemePack};
use pikko_syscore::wallpaper::{
    MAX_PHOTO_PIXELS, MAX_PHOTO_WIDTH, MAX_PHOTOS, is_photo_name, list_photos,
};

use super::prefs::Prefs;

/// The width of a thumbnail the page shows.
const THUMB_WIDTH: i32 = 320;
/// The name a pack made here carries.
const EXPORT_NAME: &str = "My Plutos theme";

const NOT_A_PICTURE: &str = "I couldn't read that picture. Try a JPEG or PNG.";
const TOO_BIG: &str = "That picture is too big. Try one under 40 megapixels.";
const TOO_MANY: &str = "There are a lot of photos already. Remove one first.";
const NOT_SAVED: &str = "I couldn't keep that picture.";
const BAD_NAME: &str = "That photo isn't there any more.";

/// Where the photos live for the signed-in person.
pub fn photos_dir() -> PathBuf {
    glib::user_data_dir().join("pikko").join("wallpapers")
}

pub struct Appearance {
    dir: PathBuf,
}

impl Appearance {
    pub fn new(dir: PathBuf) -> Appearance {
        Appearance { dir }
    }

    pub fn production() -> Appearance {
        Appearance::new(photos_dir())
    }

    /// The kept photos, by name.
    pub fn list(&self) -> Vec<String> {
        list_photos(&self.dir)
    }

    /// Keeps a copy of the picture at `src` (chosen by the person in the
    /// host's own dialog) and replies with its name. The decoding runs off
    /// the main loop.
    pub async fn add_photo(&self, src: PathBuf) -> Result<String, String> {
        let dir = self.dir.clone();
        gio::spawn_blocking(move || add_photo_in(&dir, &src))
            .await
            .map_err(|_| NOT_SAVED.to_string())?
    }

    /// Deletes a kept photo. If it was the chosen one, the wallpaper goes
    /// back to the bundled picture (the photo setting keeps its text, but no
    /// file stands behind it).
    pub fn remove_photo(&self, name: &str, prefs: &Prefs) -> Result<(), String> {
        if !is_photo_name(name) {
            return Err(BAD_NAME.into());
        }
        match std::fs::remove_file(self.dir.join(name)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err("I couldn't remove that photo.".into()),
        }
        let chosen = matches!(
            prefs.get(PrefKey::WallpaperPhoto),
            Ok(PrefValue::Str(ref s)) if s == name
        );
        let showing_photo = matches!(
            prefs.get(PrefKey::WallpaperMode),
            Ok(PrefValue::Str(ref m)) if m == "photo"
        );
        if chosen && showing_photo {
            prefs
                .set(PrefKey::WallpaperMode, PrefValue::Str("bundled".into()))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// A small JPEG of a kept photo for the page's list; `None` for a name
    /// that is not a kept photo.
    pub fn thumbnail(&self, name: &str) -> Option<Vec<u8>> {
        if !is_photo_name(name) {
            return None;
        }
        let path = self.dir.join(name);
        if !std::fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        let pixbuf = Pixbuf::from_file_at_scale(&path, THUMB_WIDTH, -1, true).ok()?;
        pixbuf.save_to_bufferv("jpeg", &[("quality", "80")]).ok()
    }

    /// The current look as a theme pack (JSON), to be saved by the host.
    pub fn export_theme(&self, prefs: &Prefs) -> Result<String, String> {
        let pack = ThemePack {
            format: 1,
            name: EXPORT_NAME.into(),
            scheme_mode: match text(prefs, PrefKey::SchemeMode).as_str() {
                "light" => SchemeMode::Light,
                "dark" => SchemeMode::Dark,
                "auto" => SchemeMode::Auto,
                _ => SchemeMode::Follow,
            },
            accent: text(prefs, PrefKey::AccentColor),
            text_scale: number(prefs, PrefKey::TextScale),
            cursor_size: whole(prefs, PrefKey::CursorSize),
            wallpaper: text(prefs, PrefKey::BundledWallpaper),
            event_sounds: !matches!(value(prefs, PrefKey::EventSounds), PrefValue::Bool(false)),
        };
        let json = serde_json::to_string_pretty(&pack).map_err(|_| NOT_SAVED.to_string())?;
        // What is saved must be something import accepts.
        themepack::parse(&json).map_err(|e| theme_words(&e))?;
        Ok(json)
    }

    /// Applies a theme pack's text. Replies with the pack's name. Nothing is
    /// changed unless every setting in it is accepted.
    pub fn import_theme(&self, json: &str, prefs: &Prefs) -> Result<String, String> {
        let pack = themepack::parse(json).map_err(|e| theme_words(&e))?;
        let mut done: Vec<(PrefKey, Option<PrefValue>)> = Vec::new();
        for (key, v) in pack.to_prefs() {
            let before = prefs.get(key).ok();
            match prefs.set(key, v) {
                Ok(()) => done.push((key, before)),
                Err(e) => {
                    for (k, old) in done.into_iter().rev() {
                        if let Some(old) = old {
                            let _ = prefs.set(k, old);
                        }
                    }
                    return Err(e.to_string());
                }
            }
        }
        Ok(pack.name)
    }
}

fn theme_words(e: &ThemeError) -> String {
    match e {
        ThemeError::TooLarge => "That theme file is too big.".into(),
        _ => "That isn't a Plutos theme file.".into(),
    }
}

/// A setting's value, or its default when the store has none.
fn value(prefs: &Prefs, k: PrefKey) -> PrefValue {
    prefs
        .get(k)
        .ok()
        .or_else(|| k.default_value())
        .unwrap_or(PrefValue::Bool(true))
}

fn text(prefs: &Prefs, k: PrefKey) -> String {
    match value(prefs, k) {
        PrefValue::Str(s) => s,
        _ => String::new(),
    }
}

fn number(prefs: &Prefs, k: PrefKey) -> f64 {
    match value(prefs, k) {
        PrefValue::Double(x) => x,
        PrefValue::Int(n) => n as f64,
        _ => 1.0,
    }
}

fn whole(prefs: &Prefs, k: PrefKey) -> i64 {
    match value(prefs, k) {
        PrefValue::Int(n) => n,
        PrefValue::Double(x) => x.round() as i64,
        _ => 24,
    }
}

/// Decodes `src`, keeps a JPEG copy in `dir` and returns its name.
pub fn add_photo_in(dir: &Path, src: &Path) -> Result<String, String> {
    // The header says the size; nothing big is decoded.
    let (_, w, h) = Pixbuf::file_info(src).ok_or_else(|| NOT_A_PICTURE.to_string())?;
    let (w, h) = (u64::try_from(w).unwrap_or(0), u64::try_from(h).unwrap_or(0));
    if w == 0 || h == 0 {
        return Err(NOT_A_PICTURE.into());
    }
    if w * h > MAX_PHOTO_PIXELS {
        return Err(TOO_BIG.into());
    }
    let wide = w > u64::from(MAX_PHOTO_WIDTH);
    let loaded = if wide {
        Pixbuf::from_file_at_scale(src, MAX_PHOTO_WIDTH as i32, -1, true)
    } else {
        Pixbuf::from_file(src)
    }
    .map_err(|_| NOT_A_PICTURE.to_string())?;
    let upright = loaded.apply_embedded_orientation().unwrap_or(loaded);
    // JPEG has no transparency: put a see-through picture on white.
    let flat = if upright.has_alpha() {
        upright
            .composite_color_simple(
                upright.width(),
                upright.height(),
                InterpType::Bilinear,
                255,
                16,
                0xffff_ffff,
                0xffff_ffff,
            )
            .unwrap_or(upright)
    } else {
        upright
    };
    let jpeg = flat
        .save_to_bufferv("jpeg", &[("quality", "90")])
        .map_err(|_| NOT_SAVED.to_string())?;
    let hash = glib::compute_checksum_for_data(glib::ChecksumType::Sha256, &jpeg)
        .ok_or_else(|| NOT_SAVED.to_string())?;
    let name = format!("{hash}.jpg");
    if !is_photo_name(&name) {
        return Err(NOT_SAVED.into());
    }

    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|_| NOT_SAVED.to_string())?;
    let target = dir.join(&name);
    if target.exists() {
        // The same picture again.
        return Ok(name);
    }
    if list_photos(dir).len() >= MAX_PHOTOS {
        return Err(TOO_MANY.into());
    }
    // Written beside, then renamed: a half-written photo never has a real name.
    let part = dir.join(format!(".{name}.part"));
    let written = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&part)?;
        f.write_all(&jpeg)?;
        f.sync_all()?;
        std::fs::rename(&part, &target)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
        return Err(NOT_SAVED.into());
    }
    Ok(name)
}
