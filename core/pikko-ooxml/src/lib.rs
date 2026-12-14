//! Open, edit and save Word (`.docx`) and Excel (`.xlsx`) files without losing anything.
//!
//! How it keeps what it does not understand: the zip is never unpacked and repacked wholesale.
//! Every part that was not changed is copied through compressed, exactly as it was. The few parts
//! an edit touches (the document body, a sheet, the styles) are read into a tree that keeps every
//! element, attribute, prefix, comment and run of text as written, are changed in place, and are
//! written back. An open and save with no edit returns the original file byte for byte.
//!
//! The Plutos document model is a view: [`DocxFile::view`] and [`XlsxFile::view`] build a
//! `pikko_doc` `Document` or `Workbook` from the file, and [`ops`] edits either one with the same
//! typed operations.
#![allow(clippy::collapsible_if, clippy::type_complexity)]

pub mod a1;
pub mod docx;
pub mod dom;
pub mod ops;
pub mod package;
mod sync;
pub mod xlsx;

pub use docx::{Comment, DocxFile, DocxInfo};
pub use ops::{
    CellChange, ColumnFill, DocChange, DocOp, Part, Range, RunFormat, SheetChanges, SheetOp,
    apply_doc_ops, apply_sheet_ops,
};
pub use xlsx::{XlsxFile, XlsxInfo};

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadOnlyReason {
    /// A `.docm` or `.xlsm`, or any file with a macro part. Opened to read, never written.
    Macros,
    /// A `.dotx` or `.xltx` template.
    Template,
}

impl ReadOnlyReason {
    pub fn words(self) -> &'static str {
        match self {
            ReadOnlyReason::Macros => {
                "This file has macros. Plutos opens it to read and never changes it."
            }
            ReadOnlyReason::Template => {
                "This is a template. Plutos opens it to read and never changes it."
            }
        }
    }
}

/// Every message is plain words, fit to show a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OoxmlError {
    TooBig(&'static str),
    Malformed(String),
    Refused(String),
    /// Password protected: the content cannot be read at all.
    Encrypted,
    ReadOnly(ReadOnlyReason),
    Unsupported(String),
    /// An edit operation could not be done; nothing was changed.
    Op(String),
}

impl fmt::Display for OoxmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OoxmlError::TooBig(w) => write!(f, "This file is too big to open safely: {w}."),
            OoxmlError::Malformed(w) => {
                write!(f, "This file is damaged or not an Office file: {w}.")
            }
            OoxmlError::Refused(w) => write!(f, "This file was refused: {w}."),
            OoxmlError::Encrypted => write!(
                f,
                "This file is password protected. Remove the password in Word or Excel, then open it again."
            ),
            OoxmlError::ReadOnly(r) => write!(f, "{}", r.words()),
            OoxmlError::Unsupported(w) => write!(f, "{w}"),
            OoxmlError::Op(w) => write!(f, "That change could not be made: {w}."),
        }
    }
}

impl std::error::Error for OoxmlError {}

/// Today as days since 1970-01-01, for `TODAY()` in formulas.
pub fn days_since_epoch(secs: i64) -> i32 {
    (secs.div_euclid(86_400)) as i32
}

/// Do two workbooks hold the same sheets, cells, formats and widths? (For tests and checks.)
pub fn xlsx_same(a: &pikko_doc::Workbook, b: &pikko_doc::Workbook) -> bool {
    sync::same_workbook(a, b)
}
