//! Builds the 30-sample fidelity corpus from code, so every sample is reviewable.
//!
//! All samples are authored here (CC0). They are modelled on everyday documents,
//! never copied from real ones. `canon_lines` and `normalise` define the text rule
//! that `core/fidelity/extract.py` mirrors exactly.

mod decks;
mod docs;
pub mod png;
mod sheets;

use pikko_doc::{
    AssetId, Block, Body, Container, Deck, Document, Kind, Run, Sheet, Workbook, save, validate,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub struct Sample {
    pub id: String,
    pub kind: Kind,
    pub file: String,
    pub bytes: Vec<u8>,
    pub container: Container,
}

#[derive(Serialize)]
pub struct Expect {
    pub pages_min: u32,
    pub pages_max: u32,
    pub headings: u32,
    pub list_items: u32,
    pub tables: u32,
    pub images: u32,
    pub charts: u32,
    pub slides: u32,
    pub text_sha256: String,
    pub text_probes: Vec<String>,
}

#[derive(Serialize)]
pub struct Entry {
    pub id: String,
    pub kind: &'static str,
    pub expect: Expect,
}

// ---------- shared builders ----------

pub(crate) fn runs(t: &str) -> Vec<Run> {
    vec![Run::plain(t)]
}

pub(crate) fn rb(t: &str) -> Run {
    Run {
        bold: true,
        ..Run::plain(t)
    }
}

pub(crate) fn asset(assets: &mut BTreeMap<AssetId, Vec<u8>>, seed: u8, w: u32, h: u32) -> AssetId {
    let bytes = png::picture(seed, w, h);
    let id = AssetId::of(&bytes);
    assets.insert(id.clone(), bytes);
    id
}

// ---------- the text rule ----------

/// Collapse every run of white space to one space and trim.
pub fn normalise(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn join_runs(r: &[Run]) -> String {
    normalise(&r.iter().map(|x| x.text.as_str()).collect::<String>())
}

fn is_number(s: &str) -> bool {
    let t = s.strip_prefix('-').unwrap_or(s);
    let mut parts = t.splitn(2, '.');
    let a = parts.next().unwrap_or("");
    let b = parts.next();
    !a.is_empty()
        && a.bytes().all(|c| c.is_ascii_digit())
        && b.is_none_or(|b| !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()))
}

/// The lines whose hash is `text_sha256`.
/// Documents: headings, paragraphs, list items and table cells in order.
/// Workbooks: text cells (not numbers, not formulas), sheet by sheet, row by row.
/// Decks: per slide, title, body, right column and notes, sorted within the slide.
pub fn canon_lines(body: &Body) -> Vec<String> {
    let mut out = Vec::new();
    match body {
        Body::Doc(d) => {
            for b in &d.blocks {
                match b {
                    Block::Heading { runs, .. } | Block::Paragraph { runs, .. } => {
                        out.push(join_runs(runs))
                    }
                    Block::List { items, .. } => out.extend(items.iter().map(|i| join_runs(i))),
                    Block::Table { rows, .. } => {
                        for row in rows {
                            out.extend(row.iter().map(|c| join_runs(c)));
                        }
                    }
                    Block::Image { .. } | Block::PageBreak => {}
                }
            }
        }
        Body::Sheet(w) => {
            for s in &w.sheets {
                let mut cells: Vec<_> = s.cells.iter().collect();
                cells.sort_by_key(|c| (c.row, c.col));
                for c in cells {
                    if !c.input.starts_with('=') && !is_number(&c.input) {
                        out.push(normalise(&c.input));
                    }
                }
            }
        }
        Body::Deck(d) => {
            for s in &d.slides {
                let mut lines = vec![join_runs(&s.title)];
                lines.extend(s.body.iter().map(|p| join_runs(p)));
                lines.extend(s.right.iter().map(|p| join_runs(p)));
                lines.push(normalise(&s.notes));
                lines.sort();
                out.extend(lines);
            }
        }
    }
    out.retain(|l| !l.is_empty());
    out
}

pub fn text_sha256(body: &Body) -> String {
    let text = canon_lines(body).join("\n");
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Up to 20 short probe strings: every line with non-ASCII text first, then lines spread
/// evenly through the rest. Each probe is the start of one line, cut at a word boundary.
pub fn probes(lines: &[String], max_chars: usize) -> Vec<String> {
    let cut = |l: &str| -> String {
        let mut s = String::new();
        for w in l.split(' ') {
            let next = if s.is_empty() {
                w.to_string()
            } else {
                format!("{s} {w}")
            };
            if !s.is_empty() && next.chars().count() > max_chars {
                break;
            }
            s = next;
        }
        s
    };
    let mut out: Vec<String> = Vec::new();
    let push = |out: &mut Vec<String>, p: String| {
        if p.chars().count() >= 4 && !out.contains(&p) && out.len() < 20 {
            out.push(p);
        }
    };
    let mut seen = std::collections::BTreeSet::new();
    let unique: Vec<&String> = lines.iter().filter(|l| seen.insert((*l).clone())).collect();
    for l in unique.iter().filter(|l| !l.is_ascii()).take(8) {
        push(&mut out, cut(l));
    }
    let ascii: Vec<&&String> = unique.iter().filter(|l| l.is_ascii()).collect();
    let want = 20usize.saturating_sub(out.len());
    if !ascii.is_empty() {
        let step = (ascii.len() as f64 / want.max(1) as f64).max(1.0);
        let mut i = 0.0;
        while (i as usize) < ascii.len() && out.len() < 20 {
            push(&mut out, cut(ascii[i as usize]));
            i += step;
        }
    }
    out
}

// ---------- page estimates ----------

fn lines_for(chars: usize, per_line: usize) -> usize {
    chars.div_ceil(per_line).max(1)
}

fn doc_pages(d: &Document) -> u32 {
    let mut lines = 0usize;
    let mut breaks = 0u32;
    for b in &d.blocks {
        match b {
            Block::Heading { runs, .. } => {
                lines += 2 + lines_for(join_runs(runs).chars().count(), 60)
            }
            Block::Paragraph { runs, .. } => {
                lines += lines_for(join_runs(runs).chars().count(), 90) + 1
            }
            Block::List { items, .. } => {
                for i in items {
                    lines += lines_for(join_runs(i).chars().count(), 85)
                }
            }
            Block::Table { rows, .. } => {
                for row in rows {
                    let cols = row.len().max(1);
                    let per = (90 / cols).max(8);
                    let tallest = row
                        .iter()
                        .map(|c| lines_for(join_runs(c).chars().count(), per))
                        .max()
                        .unwrap_or(1);
                    lines += tallest + 1;
                }
                lines += 1;
            }
            Block::Image { width_pct, .. } => lines += 25 * *width_pct as usize / 100 + 2,
            Block::PageBreak => breaks += 1,
        }
    }
    (lines.div_ceil(46) as u32 + breaks).max(1)
}

fn sheet_pages(s: &Sheet) -> u32 {
    let rows = s.cells.iter().map(|c| c.row).max().map_or(1, |r| r + 1) as usize;
    let cols = s.cells.iter().map(|c| c.col).max().map_or(1, |c| c + 1) as usize;
    let wide = if cols > 7 { 2 } else { 1 };
    (rows.div_ceil(46) * wide) as u32 + u32::from(!s.charts.is_empty())
}

fn expect_for(c: &Container, lines: &[String]) -> Expect {
    let mut e = Expect {
        pages_min: 1,
        pages_max: 1,
        headings: 0,
        list_items: 0,
        tables: 0,
        images: 0,
        charts: 0,
        slides: 0,
        text_sha256: text_sha256(&c.body),
        text_probes: vec![],
    };
    match &c.body {
        Body::Doc(d) => {
            for b in &d.blocks {
                match b {
                    Block::Heading { .. } => e.headings += 1,
                    Block::List { items, .. } => e.list_items += items.len() as u32,
                    Block::Table { .. } => e.tables += 1,
                    Block::Image { .. } => e.images += 1,
                    _ => {}
                }
            }
            let est = doc_pages(d);
            e.pages_min = (est * 6 / 10).max(1);
            e.pages_max = est * 16 / 10 + 1;
            e.text_probes = probes(lines, 40);
        }
        Body::Sheet(w) => {
            e.charts = w.sheets.iter().map(|s| s.charts.len() as u32).sum();
            let est: u32 = w.sheets.iter().map(sheet_pages).sum();
            e.pages_min = (est / 2).max(1);
            e.pages_max = est * 3 + 1;
            e.text_probes = probes(lines, 40);
        }
        Body::Deck(d) => {
            e.slides = d.slides.len() as u32;
            e.images = d.slides.iter().filter(|s| s.image.is_some()).count() as u32;
            e.pages_min = e.slides;
            e.pages_max = e.slides;
            // The probes are looked for in the PDF, which shows no speaker notes.
            let shown: Vec<String> = d
                .slides
                .iter()
                .flat_map(|s| {
                    let mut l = vec![join_runs(&s.title)];
                    l.extend(s.body.iter().map(|p| join_runs(p)));
                    l.extend(s.right.iter().map(|p| join_runs(p)));
                    l.sort();
                    l
                })
                .filter(|l| !l.is_empty())
                .collect();
            e.text_probes = probes(&shown, 18);
        }
    }
    e
}

// ---------- the corpus ----------

fn finish(id: &str, kind: Kind, body: Body, assets: BTreeMap<AssetId, Vec<u8>>) -> Sample {
    let container = Container { kind, body, assets };
    validate(&container).unwrap_or_else(|e| panic!("{id} does not validate: {e}"));
    let bytes = save(&container).unwrap_or_else(|e| panic!("{id} does not save: {e}"));
    Sample {
        id: id.to_string(),
        kind,
        file: format!("{id}.{}", kind.extension()),
        bytes,
        container,
    }
}

pub(crate) fn doc_sample(n: u32, d: Document, assets: BTreeMap<AssetId, Vec<u8>>) -> Sample {
    finish(&format!("doc-{n:02}"), Kind::Doc, Body::Doc(d), assets)
}

pub(crate) fn sheet_sample(n: u32, w: Workbook) -> Sample {
    finish(
        &format!("sheet-{n:02}"),
        Kind::Sheet,
        Body::Sheet(w),
        BTreeMap::new(),
    )
}

pub(crate) fn deck_sample(n: u32, d: Deck, assets: BTreeMap<AssetId, Vec<u8>>) -> Sample {
    finish(&format!("deck-{n:02}"), Kind::Deck, Body::Deck(d), assets)
}

/// All thirty samples, in manifest order.
pub fn build() -> Vec<Sample> {
    let mut v = docs::all();
    v.extend(sheets::all());
    v.extend(decks::all());
    v
}

pub fn manifest(samples: &[Sample]) -> String {
    let entries: Vec<Entry> = samples
        .iter()
        .map(|s| Entry {
            id: s.id.clone(),
            kind: match s.kind {
                Kind::Doc => "doc",
                Kind::Sheet => "sheet",
                Kind::Deck => "deck",
            },
            expect: expect_for(&s.container, &canon_lines(&s.container.body)),
        })
        .collect();
    let mut s = serde_json::to_string_pretty(&entries).expect("manifest serialises");
    s.push('\n');
    s
}
