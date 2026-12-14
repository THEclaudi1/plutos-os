//! PDF export. The internal types become Typst markup, which `typst` lays out (with complex-script
//! shaping) and `typst-pdf` writes with every font embedded.
//!
//! Fonts come only from `/usr/share/fonts` (Carlito, Caladea, Liberation, Noto Sans Tamil and
//! Devanagari, Lohit); nothing is fetched and no other folder is read. Sheets print as paginated
//! tables, decks as one landscape page per slide (notes left out). The output is the same bytes for
//! the same input and `today_days`: the creation date comes from `today_days`, not the clock.

use crate::docx::image_info;
use crate::{ExportError, ExportOptions};
use pikko_calc::{Engine, Value};
use pikko_doc::{
    Align, AssetId, Block, Body, Container, Deck, Document, Font, Layout, Page, Run, Theme,
    Workbook,
};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use typst::diag::{FileError, FileResult};
use typst::foundations::{Bytes, Datetime, Smart};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font as TFont, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_layout::PagedDocument;
use typst_pdf::{PdfOptions, Timestamp};

/// The only place fonts are read from.
const FONT_DIR: &str = "/usr/share/fonts";
/// Hard stop on font files read, so a strange font folder cannot make the helper huge.
const MAX_FONT_FILES: usize = 64;
const MAX_FONT_BYTES: u64 = 24 * 1024 * 1024;

/// Font families tried after the run's own, so Tamil and Devanagari glyphs are always found.
const FALLBACKS: &str = "\"Noto Sans Tamil\", \"Noto Sans Devanagari\", \"Lohit Tamil\", \"Lohit Devanagari\", \"Noto Sans\"";

fn fail(why: &str) -> ExportError {
    ExportError::Backend(why.into())
}

// ---------- the world: one main source, in-memory pictures, fonts from disk ----------

struct PdfWorld {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<TFont>,
    main: FileId,
    source: Source,
    files: HashMap<FileId, Bytes>,
    today: Datetime,
}

impl World for PdfWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        &self.book
    }
    fn main(&self) -> FileId {
        self.main
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main {
            Ok(self.source.clone())
        } else {
            Err(FileError::AccessDenied)
        }
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.files.get(&id).cloned().ok_or(FileError::AccessDenied)
    }
    fn font(&self, index: usize) -> Option<TFont> {
        self.fonts.get(index).cloned()
    }
    fn today(&self, _offset: Option<typst::foundations::Duration>) -> Option<Datetime> {
        Some(self.today)
    }
}

fn wanted_font(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if !(lower.ends_with(".ttf") || lower.ends_with(".otf") || lower.ends_with(".ttc")) {
        return false;
    }
    [
        "carlito",
        "caladea",
        "liberation",
        "lohit",
        "notosans-",
        "notosans[",
        "notoserif-",
        "notosanstamil",
        "notosansdevanagari",
    ]
    .iter()
    .any(|p| lower.starts_with(p))
}

fn collect_fonts(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    if depth > 6 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        // Symlinks are not followed: only files that really live under the font folder.
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.is_dir() {
            collect_fonts(&p, out, depth + 1);
        } else if meta.is_file()
            && meta.len() <= MAX_FONT_BYTES
            && p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(wanted_font)
        {
            out.push(p);
        }
    }
}

fn load_fonts() -> (FontBook, Vec<TFont>) {
    let mut paths = Vec::new();
    collect_fonts(Path::new(FONT_DIR), &mut paths, 0);
    paths.sort();
    paths.truncate(MAX_FONT_FILES);
    let mut book = FontBook::new();
    let mut fonts = Vec::new();
    for p in paths {
        let Ok(data) = std::fs::read(&p) else {
            continue;
        };
        for f in TFont::iter(Bytes::new(data)) {
            book.push(f.info().clone());
            fonts.push(f);
        }
    }
    (book, fonts)
}

/// Civil date for days since 1970-01-01 (proleptic Gregorian).
fn civil_from_days(z: i64) -> (i32, u8, u8) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y as i32, m as u8, d as u8)
}

// ---------- markup helpers ----------

/// A Typst string literal. Backslash, quote and every control character are escaped, so outside
/// text can never become markup or code.
fn lit(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                let _ = write!(out, "\\u{{{:x}}}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn family(f: Font) -> &'static str {
    match f {
        Font::Calibri => "Carlito",
        Font::Cambria => "Caladea",
        Font::Arial => "Liberation Sans",
        Font::TimesNewRoman => "Liberation Serif",
        Font::CourierNew => "Liberation Mono",
    }
}

fn hex(r: u8, g: u8, b: u8) -> String {
    format!("rgb(\"#{r:02x}{g:02x}{b:02x}\")")
}

/// Only plain web, mail and phone links are kept; anything else is shown as text.
fn safe_link(l: &str) -> bool {
    let t = l.trim().to_ascii_lowercase();
    t.starts_with("https://")
        || t.starts_with("http://")
        || t.starts_with("mailto:")
        || t.starts_with("tel:")
}

/// One run as Typst content (no leading `#` needed inside a content block: it starts with `#`).
fn run_markup(r: &Run, out: &mut String) {
    if r.text.is_empty() {
        return;
    }
    let mut args = Vec::new();
    if let Some(f) = r.font {
        args.push(format!("font: (\"{}\", {FALLBACKS})", family(f)));
    }
    if let Some(s) = r.size_pt {
        args.push(format!("size: {}pt", s.max(1)));
    }
    if r.bold {
        args.push("weight: \"bold\"".into());
    }
    if r.italic {
        args.push("style: \"italic\"".into());
    }
    if let Some(c) = r.color {
        args.push(format!("fill: {}", hex(c.r, c.g, c.b)));
    }
    let mut body = String::new();
    for (i, line) in r.text.split('\n').enumerate() {
        if i > 0 {
            body.push_str("#linebreak()");
        }
        if !line.is_empty() {
            let _ = write!(body, "#{}", lit(line));
        }
    }
    let mut inner = format!("#text({})[{body}]", args.join(", "));
    if r.underline {
        inner = format!("#underline[{inner}]");
    }
    match r.link.as_deref() {
        Some(l) if safe_link(l) => {
            let _ = write!(out, "#link({})[{inner}]", lit(l.trim()));
        }
        _ => out.push_str(&inner),
    }
}

fn runs_markup(runs: &[Run]) -> String {
    let mut s = String::new();
    for r in runs {
        run_markup(r, &mut s);
    }
    s
}

fn runs_empty(runs: &[Run]) -> bool {
    runs.iter().all(|r| r.text.is_empty())
}

/// A picture path inside the virtual project, with the extension Typst sniffs the format from.
fn asset_path(id: &AssetId, ext: &str) -> String {
    format!("/assets/{}.{}", id.0, ext)
}

struct Picture {
    path: String,
    w: u32,
    h: u32,
}

/// Registers a container asset as a virtual file and returns its path and pixel size.
fn picture(
    c: &Container,
    id: &AssetId,
    files: &mut HashMap<FileId, Bytes>,
) -> Result<Picture, ExportError> {
    let bytes = c
        .assets
        .get(id)
        .ok_or_else(|| fail("a picture is missing"))?;
    let (w, h, ext) = image_info(bytes).ok_or_else(|| fail("a picture cannot be read"))?;
    let path = asset_path(id, ext);
    let vp = VirtualPath::new(&path).map_err(|_| fail("a picture has an unusable name"))?;
    let fid = RootedPath::new(VirtualRoot::Project, vp).intern();
    files
        .entry(fid)
        .or_insert_with(|| Bytes::new(bytes.clone()));
    Ok(Picture {
        path,
        w: w.max(1),
        h: h.max(1),
    })
}

// ---------- document ----------

fn doc_markup(
    c: &Container,
    d: &Document,
    files: &mut HashMap<FileId, Bytes>,
) -> Result<String, ExportError> {
    let (pw, ph, paper) = match d.page {
        Page::A4 => (451.28_f64, 697.9_f64, "a4"),
        Page::Letter => (468.0, 648.0, "us-letter"),
    };
    let mut m = String::new();
    let _ = writeln!(
        m,
        "#set document(title: {})\n#set page(paper: \"{paper}\", margin: 2.54cm)\n\
#set text(font: (\"Carlito\", {FALLBACKS}), size: 11pt, hyphenate: false)\n\
#set par(justify: false, leading: 0.65em, spacing: 1em)\n\
#set heading(numbering: none)\n\
#show heading: set text(size: 12pt, weight: \"bold\")\n\
#show heading.where(level: 1): set text(size: 22pt)\n\
#show heading.where(level: 2): set text(size: 17pt)\n\
#show heading.where(level: 3): set text(size: 14pt)",
        lit(&d.title)
    );
    for b in &d.blocks {
        match b {
            Block::Heading { level, runs } => {
                let _ = writeln!(
                    m,
                    "#heading(level: {})[{}]",
                    (*level).clamp(1, 6),
                    runs_markup(runs)
                );
            }
            Block::Paragraph { align, runs } => {
                if runs_empty(runs) {
                    m.push_str("#v(1em)\n");
                    continue;
                }
                let body = runs_markup(runs);
                match align {
                    Align::Left => {
                        let _ = writeln!(m, "#par[{body}]");
                    }
                    Align::Justify => {
                        let _ = writeln!(m, "#par(justify: true)[{body}]");
                    }
                    Align::Center => {
                        let _ = writeln!(m, "#align(center)[#par[{body}]]");
                    }
                    Align::Right => {
                        let _ = writeln!(m, "#align(right)[#par[{body}]]");
                    }
                }
            }
            Block::List { ordered, items } => {
                if items.is_empty() {
                    continue;
                }
                let kind = if *ordered { "enum" } else { "list" };
                let cells: Vec<String> = items
                    .iter()
                    .map(|i| format!("[{}]", runs_markup(i)))
                    .collect();
                let _ = writeln!(m, "#{kind}(tight: true, {})", cells.join(", "));
            }
            Block::Table { header_rows, rows } => {
                let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
                if cols == 0 {
                    continue;
                }
                let head = (*header_rows as usize).min(rows.len());
                let row_markup = |row: &Vec<Vec<Run>>, bold: bool| -> String {
                    let mut cells = Vec::new();
                    for i in 0..cols {
                        let inner = row.get(i).map(|r| runs_markup(r)).unwrap_or_default();
                        cells.push(if bold {
                            format!("[#strong[{inner}]]")
                        } else {
                            format!("[{inner}]")
                        });
                    }
                    cells.join(", ")
                };
                let mut parts = Vec::new();
                if head > 0 {
                    let hr: Vec<String> =
                        rows[..head].iter().map(|r| row_markup(r, true)).collect();
                    parts.push(format!("table.header(repeat: true, {})", hr.join(", ")));
                }
                for r in &rows[head..] {
                    parts.push(row_markup(r, false));
                }
                let _ = writeln!(
                    m,
                    "#table(columns: ({}), inset: 5pt, stroke: 0.5pt + luma(150), {})\n#v(0.4em)",
                    vec!["1fr"; cols].join(", "),
                    parts.join(",\n")
                );
            }
            Block::Image {
                asset,
                alt,
                width_pct,
            } => {
                let p = picture(c, asset, files)?;
                let mut w = pw * f64::from((*width_pct).clamp(1, 100)) / 100.0;
                let max_h = ph - 24.0;
                let h = w * f64::from(p.h) / f64::from(p.w);
                if h > max_h {
                    w = max_h * f64::from(p.w) / f64::from(p.h);
                }
                let _ = writeln!(
                    m,
                    "#align(center, image({}, width: {:.2}pt, alt: {}))",
                    lit(&p.path),
                    w,
                    lit(alt)
                );
            }
            Block::PageBreak => m.push_str("#pagebreak(weak: true)\n"),
        }
    }
    Ok(m)
}

// ---------- sheets ----------

fn sheet_markup(w: &Workbook, today_days: i32) -> String {
    let engine = Engine::new(w, today_days);
    let mut m = String::new();
    let _ = writeln!(
        m,
        "#set document(title: {})\n#set page(paper: \"a4\", flipped: true, margin: 1.2cm)\n\
#set text(font: (\"Carlito\", {FALLBACKS}), size: 9pt, hyphenate: false)\n\
#let l(t) = [#t]\n#let r(t) = table.cell(align: right)[#t]\n\
#let lb(t) = [#strong[#t]]\n#let rb(t) = table.cell(align: right)[#strong[#t]]",
        lit(&w.title)
    );
    let mut first = true;
    for (si, sh) in w.sheets.iter().enumerate() {
        if !first {
            m.push_str("#pagebreak(weak: true)\n");
        }
        first = false;
        let _ = writeln!(
            m,
            "#text(size: 13pt, weight: \"bold\")[#{}]\n#v(4pt)",
            lit(&sh.name)
        );
        // Later entries for the same cell win, as in the spreadsheet.
        let mut grid: BTreeMap<u32, BTreeMap<u32, (String, bool, bool)>> = BTreeMap::new();
        for ce in &sh.cells {
            let text = engine.shown(si, ce.row, ce.col, ce.fmt);
            let num = matches!(engine.value(si, ce.row, ce.col), Value::Number(_));
            grid.entry(ce.row)
                .or_default()
                .insert(ce.col, (text, ce.bold, num));
        }
        let cols = grid
            .values()
            .filter_map(|r| r.keys().max())
            .max()
            .map_or(0, |c| *c as usize + 1);
        if cols == 0 {
            m.push_str("#text(fill: luma(120))[#\"(empty sheet)\"]\n");
            continue;
        }
        let size = match cols {
            0..=10 => 9.0,
            11..=16 => 7.5,
            _ => 6.5,
        };
        let widths: Vec<String> = (0..cols)
            .map(|i| {
                let cw = sh
                    .col_widths
                    .get(i)
                    .copied()
                    .filter(|w| *w > 0)
                    .unwrap_or(10);
                format!("{}fr", cw.clamp(3, 80))
            })
            .collect();
        // A first row that is all bold is the header, repeated on every page.
        let header = grid.values().next().is_some_and(|r| {
            let non_empty: Vec<_> = r.values().filter(|c| !c.0.is_empty()).collect();
            !non_empty.is_empty() && non_empty.iter().all(|c| c.1)
        });
        let _ = write!(
            m,
            "#{{ set text(size: {size}pt)\ntable(columns: ({}), inset: 3pt, stroke: 0.4pt + luma(170),\n",
            widths.join(", ")
        );
        let mut first_row = true;
        for row in grid.values() {
            let mut cells = Vec::with_capacity(cols);
            for c in 0..cols as u32 {
                cells.push(match row.get(&c) {
                    Some((t, b, n)) => {
                        let f = match (*n, *b) {
                            (true, true) => "rb",
                            (true, false) => "r",
                            (false, true) => "lb",
                            (false, false) => "l",
                        };
                        format!("{f}({})", lit(t))
                    }
                    None => "[]".to_string(),
                });
            }
            if first_row && header {
                let _ = writeln!(m, "table.header(repeat: true, {}),", cells.join(", "));
            } else {
                let _ = writeln!(m, "{},", cells.join(", "));
            }
            first_row = false;
        }
        m.push_str(") }\n");
    }
    m
}

// ---------- decks ----------

struct Colours {
    bg: &'static str,
    fg: &'static str,
    accent: &'static str,
    muted: &'static str,
}

fn colours(t: Theme) -> Colours {
    match t {
        Theme::Pikko => Colours {
            bg: "#FFFFFF",
            fg: "#0B1520",
            accent: "#FF8A66",
            muted: "#5B7A99",
        },
        Theme::Plain => Colours {
            bg: "#FFFFFF",
            fg: "#000000",
            accent: "#4472C4",
            muted: "#44546A",
        },
        Theme::Dark => Colours {
            bg: "#0B1520",
            fg: "#FFFFFF",
            accent: "#FF8A66",
            muted: "#9FD3FF",
        },
    }
}

fn paras(items: &[Vec<Run>]) -> String {
    let mut s = String::new();
    for p in items {
        if !runs_empty(p) {
            let _ = write!(s, "#par[{}]", runs_markup(p));
        }
    }
    s
}

fn bullets(items: &[Vec<Run>]) -> String {
    let cells: Vec<String> = items
        .iter()
        .filter(|p| !runs_empty(p))
        .map(|p| format!("[{}]", runs_markup(p)))
        .collect();
    if cells.is_empty() {
        String::new()
    } else {
        format!("#list(tight: false, spacing: 14pt, {})", cells.join(", "))
    }
}

fn deck_markup(
    c: &Container,
    d: &Deck,
    files: &mut HashMap<FileId, Bytes>,
) -> Result<String, ExportError> {
    let k = colours(d.theme);
    let mut m = String::new();
    let _ = writeln!(
        m,
        "#set document(title: {})\n\
#set text(font: (\"Carlito\", {FALLBACKS}), size: 22pt, fill: rgb(\"{fg}\"), hyphenate: false)\n\
#set par(leading: 0.6em)",
        lit(&d.title),
        fg = k.fg
    );
    let title_run = |runs: &[Run], size: u32| -> String {
        format!(
            "#text(size: {size}pt, weight: \"bold\")[{}]",
            runs_markup(runs)
        )
    };
    for s in &d.slides {
        let mut body = String::new();
        match s.layout {
            Layout::Title => {
                let _ = write!(
                    body,
                    "#align(horizon + left)[#block(width: 100%)[{}#v(18pt)#line(length: 120pt, stroke: 4pt + rgb(\"{}\"))#v(18pt)#text(size: 26pt, fill: rgb(\"{}\"))[{}]]]",
                    title_run(&s.title, 56),
                    k.accent,
                    k.muted,
                    paras(&s.body)
                );
            }
            Layout::Section => {
                let _ = write!(
                    body,
                    "#align(horizon + left)[#block(width: 100%)[#rect(width: 14pt, height: 14pt, fill: rgb(\"{}\"), stroke: none)#v(14pt){}#v(14pt)#text(size: 22pt, fill: rgb(\"{}\"))[{}]]]",
                    k.accent,
                    title_run(&s.title, 46),
                    k.muted,
                    paras(&s.body)
                );
            }
            Layout::TitleBody => {
                let _ = write!(
                    body,
                    "{}#v(6pt)#line(length: 100%, stroke: 2pt + rgb(\"{}\"))#v(18pt){}",
                    title_run(&s.title, 36),
                    k.accent,
                    bullets(&s.body)
                );
            }
            Layout::TwoColumn => {
                let _ = write!(
                    body,
                    "{}#v(6pt)#line(length: 100%, stroke: 2pt + rgb(\"{}\"))#v(18pt)#grid(columns: (1fr, 1fr), column-gutter: 36pt, [{}], [{}])",
                    title_run(&s.title, 36),
                    k.accent,
                    bullets(&s.body),
                    bullets(&s.right)
                );
            }
            Layout::Picture => {
                let pic = match &s.image {
                    Some(id) => {
                        let p = picture(c, id, files)?;
                        format!(
                            "#align(center + horizon, image({}, width: 100%, height: 100%, fit: \"contain\", alt: \"\"))",
                            lit(&p.path)
                        )
                    }
                    None => String::new(),
                };
                let text = bullets(&s.body);
                let content = if text.is_empty() {
                    pic
                } else {
                    format!("#grid(columns: (1fr, 1.5fr), column-gutter: 32pt, [{text}], [{pic}])")
                };
                let _ = write!(
                    body,
                    "{}#v(6pt)#line(length: 100%, stroke: 2pt + rgb(\"{}\"))#v(14pt)#block(width: 100%, height: 1fr)[{content}]",
                    title_run(&s.title, 36),
                    k.accent
                );
            }
        }
        // `fill` on the page, a clipped block inside it, so no slide can run onto a second page.
        let _ = writeln!(
            m,
            "#page(width: 960pt, height: 540pt, margin: 0pt, fill: rgb(\"{}\"))[#block(width: 100%, height: 100%, inset: 56pt, clip: true, breakable: false)[{body}]]",
            k.bg
        );
    }
    Ok(m)
}

// ---------- entry point ----------

pub(crate) fn pdf(c: &Container, o: &ExportOptions) -> Result<Vec<u8>, ExportError> {
    let mut files: HashMap<FileId, Bytes> = HashMap::new();
    let markup = match &c.body {
        Body::Doc(d) => doc_markup(c, d, &mut files)?,
        Body::Sheet(w) => sheet_markup(w, o.today_days),
        Body::Deck(d) => deck_markup(c, d, &mut files)?,
    };
    let title = match &c.body {
        Body::Doc(d) => d.title.clone(),
        Body::Sheet(w) => w.title.clone(),
        Body::Deck(d) => d.title.clone(),
    };

    let main = RootedPath::new(
        VirtualRoot::Project,
        VirtualPath::new("/main.typ").map_err(|_| fail("the layout file has no name"))?,
    )
    .intern();
    let (y, mo, d) = civil_from_days(i64::from(o.today_days));
    let date = Datetime::from_ymd_hms(y, mo, d, 0, 0, 0)
        .ok_or_else(|| fail("the date is out of range"))?;

    let (book, fonts) = load_fonts();
    if fonts.is_empty() {
        return Err(fail(
            "the fonts for printing are not installed on this computer",
        ));
    }
    let world = PdfWorld {
        library: LazyHash::new(Library::default()),
        book: LazyHash::new(book),
        fonts,
        main,
        source: Source::new(main, markup),
        files,
        today: date,
    };

    let doc: PagedDocument = typst::compile(&world)
        .output
        .map_err(|_| fail("the pages could not be laid out"))?;
    if doc.pages().is_empty() {
        return Err(fail("there is nothing to print"));
    }
    let opts = PdfOptions {
        ident: Smart::Custom(format!("pikko:{title}")),
        creator: Smart::Custom(Some("Plutos".to_string())),
        timestamp: Some(Timestamp::new_utc(date)),
        ..PdfOptions::default()
    };
    typst_pdf::pdf(&doc, &opts).map_err(|_| fail("the PDF could not be written"))
}
