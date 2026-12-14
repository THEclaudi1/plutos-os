//! Where a token becomes a path, and where a chosen path becomes a token.
//!
//! A page only ever holds the 32-hex token. Every use of the path behind it
//! goes through [`resolve_path`] (or [`resolve_save_path`]), which canonicalises
//! it (so a link that leaves the allowed folders is caught), checks the
//! window's [`Roots`], and checks what it points at.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use pikko_app_bridge::roots::Roots;
use pikko_app_bridge::token::{TokenTable, TokenTarget};

/// What the host's `AppCtx` offers: the window's tokens and roots. The host
/// implements this for its context so this crate need not know the host.
pub trait PathCtx {
    fn tokens(&self) -> &RefCell<TokenTable<TokenTarget>>;
    fn roots(&self) -> &Roots;
}

pub const GONE: &str = "That file isn't available any more.";
pub const OUTSIDE: &str = "That file isn't in your home folder or on one of your drives.";
pub const NOT_A_FILE: &str = "That isn't a file I can open.";

/// The path behind `token`: canonical, inside the roots, and a regular file.
pub fn resolve_path(ctx: &impl PathCtx, token: &str) -> Result<PathBuf, String> {
    let target = ctx.tokens().borrow().get(token).cloned();
    let Some(TokenTarget::Path(path)) = target else {
        return Err(GONE.into());
    };
    existing_file(ctx.roots(), &path)
}

/// `path` canonicalised, inside the roots, and a regular file (not a folder,
/// device, socket or pipe).
pub fn existing_file(roots: &Roots, path: &Path) -> Result<PathBuf, String> {
    let canonical = std::fs::canonicalize(path).map_err(|_| GONE.to_string())?;
    if !roots.contains(&canonical) {
        return Err(OUTSIDE.into());
    }
    let meta = std::fs::metadata(&canonical).map_err(|_| GONE.to_string())?;
    if !meta.is_file() {
        return Err(NOT_A_FILE.into());
    }
    Ok(canonical)
}

/// A token for a file the person chose. Checked the same way as a resolve.
pub fn issue_existing(ctx: &impl PathCtx, path: &Path) -> Result<String, String> {
    let canonical = existing_file(ctx.roots(), path)?;
    Ok(ctx
        .tokens()
        .borrow_mut()
        .issue(TokenTarget::Path(canonical)))
}

/// What a save may write to: the folder canonical and inside the roots, the
/// name plain (no separators), the extension the app's own, and, when the
/// file already exists, a regular file that is not a link.
pub fn save_target(roots: &Roots, path: &Path, extension: &str) -> Result<PathBuf, String> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty() && *n != "." && *n != "..")
        .ok_or("That isn't a name I can save under.")?;
    let name = with_extension(name, extension);
    let parent = path.parent().ok_or("That isn't a place I can save to.")?;
    let parent =
        std::fs::canonicalize(parent).map_err(|_| "That folder isn't there.".to_string())?;
    if !roots.contains(&parent) {
        return Err(OUTSIDE.into());
    }
    if !std::fs::metadata(&parent).is_ok_and(|m| m.is_dir()) {
        return Err("That isn't a folder.".into());
    }
    let target = parent.join(name);
    match std::fs::symlink_metadata(&target) {
        Ok(m) if !m.file_type().is_file() => Err("I can't save over that.".into()),
        Ok(_) | Err(_) => Ok(target),
    }
}

/// A token for a place to save to (the file need not exist yet).
pub fn issue_save_target(
    ctx: &impl PathCtx,
    path: &Path,
    extension: &str,
) -> Result<String, String> {
    let target = save_target(ctx.roots(), path, extension)?;
    Ok(ctx.tokens().borrow_mut().issue(TokenTarget::Path(target)))
}

/// The path behind a save token, checked again just before writing.
pub fn resolve_save_path(
    ctx: &impl PathCtx,
    token: &str,
    extension: &str,
) -> Result<PathBuf, String> {
    let target = ctx.tokens().borrow().get(token).cloned();
    let Some(TokenTarget::Path(path)) = target else {
        return Err(GONE.into());
    };
    save_target(ctx.roots(), &path, extension)
}

/// `name` with `.extension` at the end, unless it already ends so (any case).
pub fn with_extension(name: &str, extension: &str) -> String {
    let ext = extension.trim_start_matches('.');
    let dotted = format!(".{ext}");
    if name.len() > dotted.len()
        && name
            .to_ascii_lowercase()
            .ends_with(&dotted.to_ascii_lowercase())
    {
        name.to_owned()
    } else {
        format!("{name}{dotted}")
    }
}
