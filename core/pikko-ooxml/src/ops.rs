//! Typed edit operations. The same operations run on a Plutos `Document` or `Workbook` and on an
//! open `.docx` or `.xlsx` file, and every run returns the changed blocks or cells, before and
//! after, so a review can show a diff. The caller keeps the before-copy of the file itself.

use crate::OoxmlError;
use crate::a1;
use pikko_calc::{CalcError, Engine};
use pikko_doc::{
    Align, Block, CellEntry, Document, Font, MAX_BLOCKS, MAX_CELLS, MAX_TABLE_CELLS, NumFmt, Rgb,
    Run, Sheet, Workbook, validate_cell_input,
};
use std::collections::HashMap;

pub const MAX_OPS: usize = 200;

// ------------------------------------------------------------------ documents

/// Which text of a block a range lies in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Part {
    /// A paragraph or heading's text; for a list, the items joined by line breaks.
    #[default]
    Whole,
    /// One list item.
    Item(usize),
    /// One table cell (0-based row and column).
    Cell { row: usize, col: usize },
}

/// A span of characters (not bytes) in one block's text, `start..end`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Range {
    pub block: usize,
    pub part: Part,
    pub start: usize,
    pub end: usize,
}

/// What to set on a span; `None` leaves it as it is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunFormat {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    /// `Some(None)` clears it.
    pub font: Option<Option<Font>>,
    pub size_pt: Option<Option<u8>>,
    pub color: Option<Option<Rgb>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocOp {
    /// Insert text at a character offset. The text looks like the character before it.
    InsertText {
        block: usize,
        part: Part,
        offset: usize,
        text: String,
    },
    /// Replace a span (empty `text` deletes it). The text looks like the span's first character.
    ReplaceRange {
        range: Range,
        text: String,
    },
    FormatRange {
        range: Range,
        format: RunFormat,
    },
    /// Add a block before block `at` (`at` = number of blocks adds at the end). Not pictures.
    InsertBlock {
        at: usize,
        block: Block,
    },
    DeleteBlock {
        block: usize,
    },
    /// Add a row to a table before row `at`. The row looks like the row it is put before.
    InsertTableRow {
        block: usize,
        at: usize,
        cells: Vec<String>,
    },
    /// Level 1 to 3 makes a heading; 0 makes it an ordinary paragraph.
    SetHeading {
        block: usize,
        level: u8,
    },
    /// Line up a paragraph.
    SetAlign {
        block: usize,
        align: Align,
    },
}

/// One changed stretch of a document: `before` blocks stood at `at`, and `after` blocks stand
/// there now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocChange {
    pub op: usize,
    pub at: usize,
    pub before: Vec<Block>,
    pub after: Vec<Block>,
}

pub fn op_err(why: impl Into<String>) -> OoxmlError {
    OoxmlError::Op(why.into())
}

/// The changed stretch between two block lists, or none.
pub fn diff_blocks(op: usize, before: &[Block], after: &[Block]) -> Option<DocChange> {
    let mut p = 0;
    while p < before.len() && p < after.len() && before[p] == after[p] {
        p += 1;
    }
    let mut s = 0;
    while s < before.len() - p
        && s < after.len() - p
        && before[before.len() - 1 - s] == after[after.len() - 1 - s]
    {
        s += 1;
    }
    if p == before.len() && p == after.len() {
        return None;
    }
    Some(DocChange {
        op,
        at: p,
        before: before[p..before.len() - s].to_vec(),
        after: after[p..after.len() - s].to_vec(),
    })
}

fn same_format(a: &Run, b: &Run) -> bool {
    a.bold == b.bold
        && a.italic == b.italic
        && a.underline == b.underline
        && a.font == b.font
        && a.size_pt == b.size_pt
        && a.color == b.color
        && a.link == b.link
}

/// Drop empty runs and join neighbours that look the same.
pub fn normalize_runs(runs: Vec<Run>) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::with_capacity(runs.len());
    for r in runs {
        if r.text.is_empty() {
            continue;
        }
        if let Some(last) = out.last_mut()
            && same_format(last, &r)
        {
            last.text.push_str(&r.text);
            continue;
        }
        out.push(r);
    }
    out
}

pub fn runs_text(runs: &[Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect()
}

fn char_byte(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)
}

/// Split the runs at a character offset: (before, after).
fn split_runs(runs: &[Run], at: usize) -> (Vec<Run>, Vec<Run>) {
    let mut before = Vec::new();
    let mut after = Vec::new();
    let mut pos = 0;
    for r in runs {
        let n = r.text.chars().count();
        if pos + n <= at {
            before.push(r.clone());
        } else if pos >= at {
            after.push(r.clone());
        } else {
            let cut = char_byte(&r.text, at - pos);
            let mut a = r.clone();
            a.text = r.text[..cut].to_string();
            let mut b = r.clone();
            b.text = r.text[cut..].to_string();
            before.push(a);
            after.push(b);
        }
        pos += n;
    }
    (before, after)
}

/// The run whose format new text takes: the one holding `start` for a replace, the one before it
/// for an insert.
fn style_source(runs: &[Run], start: usize, end: usize) -> Run {
    let probe = if start < end {
        Some(start)
    } else if start > 0 {
        Some(start - 1)
    } else {
        None
    };
    let mut pos = 0;
    let mut first = None;
    for r in runs {
        let n = r.text.chars().count();
        if first.is_none() && n > 0 {
            first = Some(r);
        }
        if let Some(p) = probe
            && p >= pos
            && p < pos + n
        {
            return Run {
                text: String::new(),
                ..r.clone()
            };
        }
        pos += n;
    }
    first.map_or_else(Run::default, |r| Run {
        text: String::new(),
        ..r.clone()
    })
}

pub fn replace_in_runs(
    runs: &[Run],
    start: usize,
    end: usize,
    text: &str,
) -> Result<Vec<Run>, OoxmlError> {
    let total = runs_text(runs).chars().count();
    if start > end || end > total {
        return Err(op_err(format!(
            "the span {start}..{end} is outside the text (it has {total} characters)"
        )));
    }
    let src = style_source(runs, start, end);
    let (head, _) = split_runs(runs, start);
    let (_, tail) = split_runs(runs, end);
    let mut out = head;
    if !text.is_empty() {
        out.push(Run {
            text: text.to_string(),
            ..src
        });
    }
    out.extend(tail);
    Ok(normalize_runs(out))
}

pub fn format_in_runs(
    runs: &[Run],
    start: usize,
    end: usize,
    f: &RunFormat,
) -> Result<Vec<Run>, OoxmlError> {
    let total = runs_text(runs).chars().count();
    if start > end || end > total {
        return Err(op_err(format!(
            "the span {start}..{end} is outside the text (it has {total} characters)"
        )));
    }
    let (head, rest) = split_runs(runs, start);
    let (mut mid, tail) = split_runs(&rest, end - start);
    for r in &mut mid {
        if let Some(b) = f.bold {
            r.bold = b;
        }
        if let Some(b) = f.italic {
            r.italic = b;
        }
        if let Some(b) = f.underline {
            r.underline = b;
        }
        if let Some(s) = f.size_pt {
            r.size_pt = s;
        }
        if let Some(c) = f.color {
            r.color = c;
        }
        if let Some(c) = f.font {
            r.font = c;
        }
    }
    let mut out = head;
    out.extend(mid);
    out.extend(tail);
    Ok(normalize_runs(out))
}

/// Check a new block before it goes into a document.
pub fn check_new_block(b: &Block) -> Result<(), OoxmlError> {
    match b {
        Block::Heading { level, .. } if !(1..=3).contains(level) => {
            Err(op_err("a heading level is 1, 2 or 3"))
        }
        Block::Image { .. } => Err(op_err(
            "adding a picture to a document is not supported yet",
        )),
        Block::Table { header_rows, rows } => {
            if rows.is_empty() || rows.iter().any(|r| r.is_empty()) {
                return Err(op_err("a table needs at least one row and one column"));
            }
            if rows.iter().map(|r| r.len()).sum::<usize>() > MAX_TABLE_CELLS {
                return Err(op_err("a table has more than 10,000 cells"));
            }
            if *header_rows as usize > rows.len() {
                return Err(op_err("a table has more header rows than rows"));
            }
            Ok(())
        }
        Block::List { items, .. } if items.is_empty() => {
            Err(op_err("a list needs at least one item"))
        }
        _ => Ok(()),
    }
}

/// The paragraphs (run lists) a range or offset can address, with the "paragraph" boundaries
/// the global character offsets count across (one line break between paragraphs).
fn paras_mut(b: &mut Block, part: Part) -> Result<Vec<&mut Vec<Run>>, OoxmlError> {
    match (b, part) {
        (Block::Paragraph { runs, .. } | Block::Heading { runs, .. }, Part::Whole) => {
            Ok(vec![runs])
        }
        (Block::List { items, .. }, Part::Whole) => Ok(items.iter_mut().collect()),
        (Block::List { items, .. }, Part::Item(i)) => items
            .get_mut(i)
            .map(|r| vec![r])
            .ok_or_else(|| op_err("that list has no such item")),
        (Block::Table { rows, .. }, Part::Cell { row, col }) => rows
            .get_mut(row)
            .and_then(|r| r.get_mut(col))
            .map(|c| vec![c])
            .ok_or_else(|| op_err("that table has no such cell")),
        (Block::Table { .. }, _) => Err(op_err("name a table cell to edit its text")),
        (Block::Image { .. } | Block::PageBreak, _) => {
            Err(op_err("that block has no text to edit"))
        }
        _ => Err(op_err("that part does not belong to this kind of block")),
    }
}

/// Locate a global span in a list of paragraphs: (paragraph, start, end) with offsets local.
pub fn locate(
    lens: &[usize],
    start: usize,
    end: usize,
) -> Result<(usize, usize, usize), OoxmlError> {
    let mut base = 0;
    for (i, n) in lens.iter().enumerate() {
        let top = base + n;
        if start >= base && start <= top {
            if end > top || end < start {
                return Err(op_err(
                    "a span cannot cross from one paragraph into the next",
                ));
            }
            return Ok((i, start - base, end - base));
        }
        base = top + 1;
    }
    Err(op_err(format!(
        "the span {start}..{end} is outside the text"
    )))
}

fn block_mut(d: &mut Document, i: usize) -> Result<&mut Block, OoxmlError> {
    let n = d.blocks.len();
    d.blocks
        .get_mut(i)
        .ok_or_else(|| op_err(format!("there is no block {i} (the document has {n})")))
}

/// Apply operations to a Plutos document. All or none: on an error the document is unchanged.
pub fn apply_doc_ops(d: &mut Document, ops: &[DocOp]) -> Result<Vec<DocChange>, OoxmlError> {
    if ops.len() > MAX_OPS {
        return Err(op_err("more than 200 operations at once"));
    }
    let mut work = d.clone();
    let mut changes = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let before = work.blocks.clone();
        apply_one_doc_op(&mut work, op)?;
        if work.blocks.len() > MAX_BLOCKS {
            return Err(op_err("the document would have more than 5000 blocks"));
        }
        if let Some(c) = diff_blocks(i, &before, &work.blocks) {
            changes.push(c);
        }
    }
    *d = work;
    Ok(changes)
}

fn edit_text(
    d: &mut Document,
    block: usize,
    part: Part,
    start: usize,
    end: usize,
    f: &dyn Fn(&[Run], usize, usize) -> Result<Vec<Run>, OoxmlError>,
) -> Result<(), OoxmlError> {
    let b = block_mut(d, block)?;
    let mut paras = paras_mut(b, part)?;
    let lens: Vec<usize> = paras.iter().map(|p| runs_text(p).chars().count()).collect();
    let (pi, s, e) = locate(&lens, start, end)?;
    let new = f(paras[pi], s, e)?;
    *paras[pi] = new;
    Ok(())
}

fn apply_one_doc_op(d: &mut Document, op: &DocOp) -> Result<(), OoxmlError> {
    match op {
        DocOp::InsertText {
            block,
            part,
            offset,
            text,
        } => edit_text(d, *block, *part, *offset, *offset, &|r, s, e| {
            replace_in_runs(r, s, e, text)
        }),
        DocOp::ReplaceRange { range, text } => edit_text(
            d,
            range.block,
            range.part,
            range.start,
            range.end,
            &|r, s, e| replace_in_runs(r, s, e, text),
        ),
        DocOp::FormatRange { range, format } => edit_text(
            d,
            range.block,
            range.part,
            range.start,
            range.end,
            &|r, s, e| format_in_runs(r, s, e, format),
        ),
        DocOp::InsertBlock { at, block } => {
            check_new_block(block)?;
            if *at > d.blocks.len() {
                return Err(op_err("there is no such place to insert a block"));
            }
            d.blocks.insert(*at, normalize_block(block.clone()));
            Ok(())
        }
        DocOp::DeleteBlock { block } => {
            block_mut(d, *block)?;
            d.blocks.remove(*block);
            Ok(())
        }
        DocOp::InsertTableRow { block, at, cells } => {
            let b = block_mut(d, *block)?;
            let Block::Table { header_rows, rows } = b else {
                return Err(op_err("that block is not a table"));
            };
            if rows.is_empty() {
                return Err(op_err("that table has no rows"));
            }
            if *at > rows.len() {
                return Err(op_err("there is no such place to insert a row"));
            }
            if *at < *header_rows as usize {
                return Err(op_err("a row cannot go inside the header rows"));
            }
            let (template, is_header) = match rows.get(*at) {
                Some(r) => (r, false),
                None => (&rows[rows.len() - 1], rows.len() <= *header_rows as usize),
            };
            if cells.len() > template.len() {
                return Err(op_err("the row has more cells than the table has columns"));
            }
            let row: Vec<Vec<Run>> = (0..template.len())
                .map(|i| {
                    let text = cells.get(i).map_or("", String::as_str);
                    if text.is_empty() {
                        return Vec::new();
                    }
                    let src = if is_header {
                        Run::default()
                    } else {
                        style_source(&template[i], 0, 1)
                    };
                    vec![Run {
                        text: text.to_string(),
                        ..src
                    }]
                })
                .collect();
            if rows.iter().map(|r| r.len()).sum::<usize>() + row.len() > MAX_TABLE_CELLS {
                return Err(op_err("a table has more than 10,000 cells"));
            }
            rows.insert(*at, row);
            Ok(())
        }
        DocOp::SetHeading { block, level } => {
            let b = block_mut(d, *block)?;
            let runs = match b {
                Block::Paragraph { runs, .. } | Block::Heading { runs, .. } => runs.clone(),
                _ => {
                    return Err(op_err(
                        "only a paragraph or heading can be set as a heading",
                    ));
                }
            };
            *b = match level {
                0 => Block::Paragraph {
                    align: Align::Left,
                    runs,
                },
                1..=3 => Block::Heading {
                    level: *level,
                    runs,
                },
                _ => return Err(op_err("a heading level is 1, 2 or 3")),
            };
            Ok(())
        }
        DocOp::SetAlign { block, align } => match block_mut(d, *block)? {
            Block::Paragraph { align: a, .. } => {
                *a = *align;
                Ok(())
            }
            _ => Err(op_err("only a paragraph can be lined up")),
        },
    }
}

pub fn normalize_block(b: Block) -> Block {
    match b {
        Block::Heading { level, runs } => Block::Heading {
            level,
            runs: normalize_runs(runs),
        },
        Block::Paragraph { align, runs } => Block::Paragraph {
            align,
            runs: normalize_runs(runs),
        },
        Block::List { ordered, items } => Block::List {
            ordered,
            items: items.into_iter().map(normalize_runs).collect(),
        },
        Block::Table { header_rows, rows } => Block::Table {
            header_rows,
            rows: rows
                .into_iter()
                .map(|r| r.into_iter().map(normalize_runs).collect())
                .collect(),
        },
        o => o,
    }
}

// --------------------------------------------------------------------- sheets

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColumnFill {
    /// One value for each row under the header, top down.
    Values(Vec<String>),
    /// A formula for each row; `{row}` stands for the row number (`=B{row}*2`).
    Formula(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SheetOp {
    /// `(A1 name, input)`; an empty input clears the cell.
    SetCells {
        sheet: String,
        cells: Vec<(String, String)>,
    },
    /// Put a header in the first used row, after the last used column, and fill below it.
    AddColumn {
        sheet: String,
        header: String,
        fill: ColumnFill,
    },
    SetFormula {
        sheet: String,
        cell: String,
        formula: String,
    },
    /// Also rewrites formulas, chart ranges and defined names that use the old name.
    RenameSheet { from: String, to: String },
    /// Number format and bold for one cell; `None` leaves that as it is.
    SetFormat {
        sheet: String,
        cell: String,
        fmt: Option<NumFmt>,
        bold: Option<bool>,
    },
    /// A column's width in characters (0 for the default). `col` is 0-based.
    SetColumnWidth { sheet: String, col: u32, width: u16 },
}

/// One cell that changed: what was typed in it and what it showed, before and after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellChange {
    pub op: usize,
    pub sheet: String,
    pub cell: String,
    pub before: String,
    pub after: String,
    pub before_shown: String,
    pub after_shown: String,
    /// True when the cell only changed because a cell it uses changed.
    pub recalculated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SheetChanges {
    pub cells: Vec<CellChange>,
    /// `(old, new)` for each renamed sheet.
    pub renamed: Vec<(String, String)>,
}

pub(crate) fn sheet_index(wb: &Workbook, name: &str) -> Result<usize, OoxmlError> {
    wb.sheets
        .iter()
        .position(|s| s.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| op_err(format!("there is no sheet called {name}")))
}

pub(crate) fn check_sheet_name(
    wb: &Workbook,
    new: &str,
    except: Option<usize>,
) -> Result<(), OoxmlError> {
    if new.is_empty()
        || new.chars().count() > 31
        || new
            .chars()
            .any(|c| c.is_control() || "[]:*?/\\'!".contains(c))
        || new.starts_with('\'')
    {
        return Err(op_err(
            "a sheet name is empty, too long, or has a character that is not allowed",
        ));
    }
    if wb
        .sheets
        .iter()
        .enumerate()
        .any(|(i, s)| Some(i) != except && s.name.eq_ignore_ascii_case(new))
    {
        return Err(op_err("two sheets would have the same name"));
    }
    Ok(())
}

/// A cell edit already worked out: where, and what it was and is.
#[derive(Debug, Clone)]
pub struct CellEdit {
    pub sheet: usize,
    pub row: u32,
    pub col: u32,
    pub input: String,
}

/// What a run of operations did to the cells, in order, for a caller that writes a file.
#[derive(Debug, Clone)]
pub enum Edit {
    Cell(CellEdit),
    Format {
        sheet: usize,
        row: u32,
        col: u32,
        fmt: Option<NumFmt>,
        bold: Option<bool>,
    },
    Width {
        sheet: usize,
        col: u32,
        width: u16,
    },
}

/// Turn sheet operations into plain cell edits against this workbook, in order, checking each.
/// (A rename is returned as `Err` to the caller's loop, so it is handled there.)
pub(crate) fn expand_cell_op(wb: &Workbook, op: &SheetOp) -> Result<Vec<CellEdit>, OoxmlError> {
    let names: Vec<&str> = wb.sheets.iter().map(|s| s.name.as_str()).collect();
    let check = |input: &str| validate_cell_input(input, &names).map_err(|e| op_err(e.to_string()));
    match op {
        SheetOp::SetCells { sheet, cells } => {
            let si = sheet_index(wb, sheet)?;
            cells
                .iter()
                .map(|(a, input)| {
                    let (row, col) =
                        a1::parse_cell(a).ok_or_else(|| op_err(format!("{a} is not a cell")))?;
                    check(input)?;
                    Ok(CellEdit {
                        sheet: si,
                        row,
                        col,
                        input: input.clone(),
                    })
                })
                .collect()
        }
        SheetOp::SetFormula {
            sheet,
            cell,
            formula,
        } => {
            let si = sheet_index(wb, sheet)?;
            let (row, col) =
                a1::parse_cell(cell).ok_or_else(|| op_err(format!("{cell} is not a cell")))?;
            let input = if formula.starts_with('=') {
                formula.clone()
            } else {
                format!("={formula}")
            };
            check(&input)?;
            Ok(vec![CellEdit {
                sheet: si,
                row,
                col,
                input,
            }])
        }
        SheetOp::AddColumn {
            sheet,
            header,
            fill,
        } => {
            let si = sheet_index(wb, sheet)?;
            let cells = &wb.sheets[si].cells;
            let live: Vec<&CellEntry> = cells.iter().filter(|c| !c.input.is_empty()).collect();
            let (first_row, last_row, col) = if live.is_empty() {
                (0, 0, 0)
            } else {
                (
                    live.iter().map(|c| c.row).min().unwrap_or(0),
                    live.iter().map(|c| c.row).max().unwrap_or(0),
                    live.iter().map(|c| c.col).max().unwrap_or(0) + 1,
                )
            };
            if col >= 16_384 {
                return Err(op_err("the sheet has no room for another column"));
            }
            check(header)?;
            let mut out = vec![CellEdit {
                sheet: si,
                row: first_row,
                col,
                input: header.clone(),
            }];
            match fill {
                ColumnFill::Values(v) => {
                    for (i, input) in v.iter().enumerate() {
                        check(input)?;
                        out.push(CellEdit {
                            sheet: si,
                            row: first_row + 1 + i as u32,
                            col,
                            input: input.clone(),
                        });
                    }
                }
                ColumnFill::Formula(t) => {
                    if live.is_empty() || last_row == first_row {
                        return Err(op_err("there are no rows under a header to fill"));
                    }
                    for r in first_row + 1..=last_row {
                        let input = t.replace("{row}", &(r + 1).to_string());
                        let input = if input.starts_with('=') {
                            input
                        } else {
                            format!("={input}")
                        };
                        check(&input)?;
                        out.push(CellEdit {
                            sheet: si,
                            row: r,
                            col,
                            input,
                        });
                    }
                }
            }
            if out.iter().any(|e| e.row >= 1_048_576) {
                return Err(op_err("the column would run past the last row"));
            }
            Ok(out)
        }
        SheetOp::RenameSheet { .. }
        | SheetOp::SetFormat { .. }
        | SheetOp::SetColumnWidth { .. } => Ok(Vec::new()),
    }
}

pub(crate) fn put_cell(sheet: &mut Sheet, row: u32, col: u32, input: &str) {
    if let Some(i) = sheet
        .cells
        .iter()
        .position(|c| c.row == row && c.col == col)
    {
        let c = &mut sheet.cells[i];
        if input.is_empty() && c.fmt == NumFmt::General && !c.bold {
            sheet.cells.remove(i);
        } else {
            c.input = input.to_string();
        }
    } else if !input.is_empty() {
        sheet.cells.push(CellEntry {
            row,
            col,
            input: input.to_string(),
            fmt: NumFmt::General,
            bold: false,
        });
    }
}

pub(crate) fn set_format(
    sheet: &mut Sheet,
    row: u32,
    col: u32,
    fmt: Option<NumFmt>,
    bold: Option<bool>,
) {
    let i = match sheet
        .cells
        .iter()
        .position(|c| c.row == row && c.col == col)
    {
        Some(i) => i,
        None => {
            sheet.cells.push(CellEntry {
                row,
                col,
                input: String::new(),
                fmt: NumFmt::General,
                bold: false,
            });
            sheet.cells.len() - 1
        }
    };
    let c = &mut sheet.cells[i];
    if let Some(f) = fmt {
        c.fmt = f;
    }
    if let Some(b) = bold {
        c.bold = b;
    }
    if c.input.is_empty() && c.fmt == NumFmt::General && !c.bold {
        sheet.cells.remove(i);
    }
}

pub(crate) fn rename_in_workbook(
    wb: &mut Workbook,
    from: &str,
    to: &str,
) -> Vec<(usize, u32, u32)> {
    let mut touched = Vec::new();
    for (si, s) in wb.sheets.iter_mut().enumerate() {
        for c in &mut s.cells {
            if c.input.starts_with('=') {
                let n = a1::rename_sheet_in_formula(&c.input, from, to);
                if n != c.input {
                    c.input = n;
                    touched.push((si, c.row, c.col));
                }
            }
        }
        for ch in &mut s.charts {
            for se in &mut ch.series {
                se.values = fix_range(&se.values, from, to);
                if let Some(l) = &mut se.labels {
                    *l = fix_range(l, from, to);
                }
            }
        }
    }
    touched
}

fn fix_range(r: &str, from: &str, to: &str) -> String {
    // A chart range is `Sheet!A1:B2`; the formula rewrite handles it as it is.
    a1::rename_sheet_in_formula(r, from, to)
}

/// A key for cells: (sheet, row, col).
type Key = (usize, u32, u32);

/// Applies sheet operations to a workbook, keeping a formula engine in step so every change
/// reports what the cell showed before and after, and which other cells were recalculated.
pub struct SheetRunner<'a> {
    pub wb: &'a mut Workbook,
    engine: Engine,
    today_days: i32,
    shown: HashMap<Key, String>,
    pub changes: SheetChanges,
    /// Cell edits made, in order, for a caller that writes them somewhere else.
    pub edits: Vec<Edit>,
    pub renames: Vec<(String, String)>,
}

impl<'a> SheetRunner<'a> {
    pub fn new(wb: &'a mut Workbook, today_days: i32) -> SheetRunner<'a> {
        let engine = Engine::new(wb, today_days);
        let mut shown = HashMap::new();
        for (si, s) in wb.sheets.iter().enumerate() {
            for c in &s.cells {
                if c.input.starts_with('=') {
                    shown.insert((si, c.row, c.col), engine.shown(si, c.row, c.col, c.fmt));
                }
            }
        }
        SheetRunner {
            wb,
            engine,
            today_days,
            shown,
            changes: SheetChanges::default(),
            edits: Vec::new(),
            renames: Vec::new(),
        }
    }

    /// The value a cell has now, for writing a saved result next to its formula.
    pub fn value(&self, sheet: usize, row: u32, col: u32) -> pikko_calc::Value {
        self.engine.value(sheet, row, col)
    }

    fn fmt_of(&self, k: Key) -> NumFmt {
        self.wb.sheets[k.0]
            .cells
            .iter()
            .find(|c| c.row == k.1 && c.col == k.2)
            .map_or(NumFmt::General, |c| c.fmt)
    }

    fn input_of(&self, k: Key) -> String {
        self.wb.sheets[k.0]
            .cells
            .iter()
            .find(|c| c.row == k.1 && c.col == k.2)
            .map(|c| c.input.clone())
            .unwrap_or_default()
    }

    pub fn apply(&mut self, i: usize, op: &SheetOp) -> Result<(), OoxmlError> {
        match op {
            SheetOp::RenameSheet { from, to } => return self.rename(i, from, to),
            SheetOp::SetFormat {
                sheet,
                cell,
                fmt,
                bold,
            } => {
                let si = sheet_index(self.wb, sheet)?;
                let (row, col) =
                    a1::parse_cell(cell).ok_or_else(|| op_err(format!("{cell} is not a cell")))?;
                set_format(&mut self.wb.sheets[si], row, col, *fmt, *bold);
                self.edits.push(Edit::Format {
                    sheet: si,
                    row,
                    col,
                    fmt: *fmt,
                    bold: *bold,
                });
                return Ok(());
            }
            SheetOp::SetColumnWidth { sheet, col, width } => {
                let si = sheet_index(self.wb, sheet)?;
                if *col >= 16_384 || *width > 255 {
                    return Err(op_err(
                        "that column or width is outside what a sheet can hold",
                    ));
                }
                let w = &mut self.wb.sheets[si].col_widths;
                if w.len() <= *col as usize {
                    w.resize(*col as usize + 1, 0);
                }
                w[*col as usize] = *width;
                while w.last() == Some(&0) {
                    w.pop();
                }
                self.edits.push(Edit::Width {
                    sheet: si,
                    col: *col,
                    width: *width,
                });
                return Ok(());
            }
            _ => {}
        }
        let edits = expand_cell_op(self.wb, op)?;
        let total: usize = self.wb.sheets.iter().map(|s| s.cells.len()).sum();
        if total + edits.len() > MAX_CELLS {
            return Err(op_err("the workbook would have more than 200,000 cells"));
        }
        for e in edits {
            let key = (e.sheet, e.row, e.col);
            let before_input = self.input_of(key);
            let fmt = self.fmt_of(key);
            let before_shown = self.engine.shown(e.sheet, e.row, e.col, fmt);
            let changed =
                self.engine
                    .set(e.sheet, e.row, e.col, &e.input)
                    .map_err(|x| match x {
                        CalcError::Cycle => op_err(format!(
                            "{} would make a formula that refers to itself",
                            a1::cell_name(e.row, e.col)
                        )),
                        CalcError::BadFormula(w) => op_err(w),
                        CalcError::Unsupported(f) => op_err(format!("{f} is not supported")),
                    })?;
            put_cell(&mut self.wb.sheets[e.sheet], e.row, e.col, &e.input);
            let name = self.wb.sheets[e.sheet].name.clone();
            let after_shown = self.engine.shown(e.sheet, e.row, e.col, self.fmt_of(key));
            if before_input != e.input || before_shown != after_shown {
                self.changes.cells.push(CellChange {
                    op: i,
                    sheet: name.clone(),
                    cell: a1::cell_name(e.row, e.col),
                    before: before_input,
                    after: e.input.clone(),
                    before_shown,
                    after_shown: after_shown.clone(),
                    recalculated: false,
                });
            }
            self.shown.remove(&key);
            if e.input.starts_with('=') {
                self.shown.insert(key, after_shown);
            }
            for c in changed {
                let k = (c.sheet, c.row, c.col);
                if k == key {
                    continue;
                }
                let now = self.engine.shown(c.sheet, c.row, c.col, self.fmt_of(k));
                let was = self.shown.insert(k, now.clone()).unwrap_or_default();
                if was != now {
                    let input = self.input_of(k);
                    self.changes.cells.push(CellChange {
                        op: i,
                        sheet: self.wb.sheets[c.sheet].name.clone(),
                        cell: a1::cell_name(c.row, c.col),
                        before: input.clone(),
                        after: input,
                        before_shown: was,
                        after_shown: now,
                        recalculated: true,
                    });
                }
            }
            self.edits.push(Edit::Cell(e));
        }
        Ok(())
    }

    fn rename(&mut self, i: usize, from: &str, to: &str) -> Result<(), OoxmlError> {
        let si = sheet_index(self.wb, from)?;
        check_sheet_name(self.wb, to, Some(si))?;
        let old = self.wb.sheets[si].name.clone();
        let before: Vec<(Key, String)> = self
            .wb
            .sheets
            .iter()
            .enumerate()
            .flat_map(|(s, sh)| {
                sh.cells
                    .iter()
                    .filter(|c| c.input.starts_with('='))
                    .map(move |c| ((s, c.row, c.col), c.input.clone()))
            })
            .collect();
        self.wb.sheets[si].name = to.to_string();
        rename_in_workbook(self.wb, &old, to);
        for (k, was) in before {
            let now = self.input_of(k);
            if now != was {
                let shown = self.shown.get(&k).cloned().unwrap_or_default();
                self.changes.cells.push(CellChange {
                    op: i,
                    sheet: self.wb.sheets[k.0].name.clone(),
                    cell: a1::cell_name(k.1, k.2),
                    before: was,
                    after: now,
                    before_shown: shown.clone(),
                    after_shown: shown,
                    recalculated: false,
                });
            }
        }
        self.changes.renamed.push((old.clone(), to.to_string()));
        self.renames.push((old, to.to_string()));
        self.engine = Engine::new(self.wb, self.today_days);
        Ok(())
    }
}

/// Apply operations to a Plutos workbook. All or none.
pub fn apply_sheet_ops(
    wb: &mut Workbook,
    ops: &[SheetOp],
    today_days: i32,
) -> Result<SheetChanges, OoxmlError> {
    if ops.len() > MAX_OPS {
        return Err(op_err("more than 200 operations at once"));
    }
    let mut work = wb.clone();
    let changes = {
        let mut run = SheetRunner::new(&mut work, today_days);
        for (i, op) in ops.iter().enumerate() {
            run.apply(i, op)?;
        }
        run.changes
    };
    *wb = work;
    Ok(changes)
}

pub fn normalize_blocks(blocks: &[Block]) -> Vec<Block> {
    blocks.iter().cloned().map(normalize_block).collect()
}
