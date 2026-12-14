//! Reading the files a person points at, as text for the model. Only Pikko
//! documents and plain text, only inside the home folder, nothing big.

use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use pikko_doc::{Block, Body, Container, Run, load};

use super::{GenError, SourceText};

pub const MAX_SOURCE_FILE: u64 = 2 * 1024 * 1024;
pub const MAX_SOURCE_TEXT: usize = 200 * 1024;
pub const MAX_SHEET_CELLS: usize = 5000;
pub const MAX_SOURCE_FILES: usize = 5;
pub const UNREADABLE: &str = "I can read Plutos documents and plain text for now.";
const OUTSIDE: &str = "I can only read files in your home folder.";

/// A file that exists, is a regular file, and lies inside `home` once every
/// link on the way is followed. Returns its canonical path.
pub fn resolve_in_home(home: &Path, raw: &str) -> Result<PathBuf, GenError> {
    let p = Path::new(raw);
    if !p.is_absolute() || p.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(GenError::Refused(OUTSIDE.into()));
    }
    let home = home
        .canonicalize()
        .map_err(|_| GenError::Refused(OUTSIDE.into()))?;
    let canonical = p
        .canonicalize()
        .map_err(|_| GenError::Refused("I couldn't find that file.".into()))?;
    if !canonical.starts_with(&home) || canonical == home {
        return Err(GenError::Refused(OUTSIDE.into()));
    }
    let meta = fs::metadata(&canonical)
        .map_err(|_| GenError::Refused("I couldn't find that file.".into()))?;
    if !meta.is_file() {
        return Err(GenError::Refused(UNREADABLE.into()));
    }
    Ok(canonical)
}

fn extension(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Checks one source file named in `docs.create`: in the home folder, a
/// regular file of at most 2 MB, and a kind of file I can read.
pub fn check_source(home: &Path, raw: &str) -> Result<PathBuf, GenError> {
    let path = resolve_in_home(home, raw)?;
    if !matches!(
        extension(&path).as_str(),
        "pikkodoc" | "pikkosheet" | "pikkoslides" | "txt" | "md"
    ) {
        return Err(GenError::Refused(UNREADABLE.into()));
    }
    let len = fs::metadata(&path).map(|m| m.len()).unwrap_or(u64::MAX);
    if len > MAX_SOURCE_FILE {
        return Err(GenError::Refused(
            "That file is too big for me to read (2 MB at most).".into(),
        ));
    }
    Ok(path)
}

/// Cuts text to at most `max` bytes, on a character boundary.
pub fn cut(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

fn runs_text(runs: &[Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect()
}

fn paragraphs(ps: &[Vec<Run>]) -> impl Iterator<Item = String> + '_ {
    ps.iter().map(|p| runs_text(p))
}

fn extract(c: &Container) -> String {
    let mut lines: Vec<String> = Vec::new();
    match &c.body {
        Body::Doc(d) => {
            lines.push(d.title.clone());
            for b in &d.blocks {
                match b {
                    Block::Heading { runs, .. } | Block::Paragraph { runs, .. } => {
                        lines.push(runs_text(runs))
                    }
                    Block::List { items, .. } => {
                        lines.extend(paragraphs(items).map(|t| format!("- {t}")))
                    }
                    Block::Table { rows, .. } => {
                        for row in rows {
                            lines.push(paragraphs(row).collect::<Vec<_>>().join(" | "));
                        }
                    }
                    Block::Image { alt, .. } => lines.push(alt.clone()),
                    Block::PageBreak => {}
                }
            }
        }
        Body::Sheet(w) => {
            let mut left = MAX_SHEET_CELLS;
            for s in &w.sheets {
                if w.sheets.len() > 1 && left > 0 {
                    lines.push(format!("Sheet: {}", s.name));
                }
                for cell in s.cells.iter().take(left) {
                    lines.push(format!("{},{}: {}", cell.row, cell.col, cell.input));
                }
                left = left.saturating_sub(s.cells.len());
            }
        }
        Body::Deck(d) => {
            lines.push(d.title.clone());
            for (n, s) in d.slides.iter().enumerate() {
                lines.push(format!("Slide {}: {}", n + 1, runs_text(&s.title)));
                lines.extend(paragraphs(&s.body));
                lines.extend(paragraphs(&s.right));
                if !s.notes.is_empty() {
                    lines.push(format!("Notes: {}", s.notes));
                }
            }
        }
    }
    lines.join("\n")
}

/// The text of one file, at most 200 KB. `path` must already have passed
/// [`check_source`]; the size is checked again while reading.
pub fn source_text(path: &Path) -> Result<SourceText, GenError> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(MAX_SOURCE_FILE + 1).read_to_end(&mut bytes))
        .map_err(|_| GenError::Refused("I couldn't read that file.".into()))?;
    if bytes.len() as u64 > MAX_SOURCE_FILE {
        return Err(GenError::Refused(
            "That file is too big for me to read (2 MB at most).".into(),
        ));
    }
    let text = match extension(path).as_str() {
        "pikkodoc" | "pikkosheet" | "pikkoslides" => {
            let c = load(&bytes).map_err(|e| GenError::Refused(e.to_string()))?;
            extract(&c)
        }
        "txt" | "md" => String::from_utf8(bytes).map_err(|_| {
            GenError::Refused("I can only read text files saved as plain UTF-8.".into())
        })?,
        _ => return Err(GenError::Refused(UNREADABLE.into())),
    };
    Ok(SourceText {
        name,
        text: cut(text, MAX_SOURCE_TEXT),
    })
}

/// The text of several files, at most 200 KB in all.
pub fn source_texts(paths: &[PathBuf]) -> Result<Vec<SourceText>, GenError> {
    let mut left = MAX_SOURCE_TEXT;
    let mut out = Vec::new();
    for p in paths {
        let mut s = source_text(p)?;
        s.text = cut(s.text, left);
        left -= s.text.len();
        out.push(s);
    }
    Ok(out)
}
