//! Pikko export: turns a validated container into a Word (.docx), Excel (.xlsx) or PowerPoint (.pptx) file.
//!
//! The writers are small and hand-made on `zip`, so the output is byte-for-byte the same for
//! the same input and `today_days` (fixed entry order, fixed entry dates, no clock reads).
//! PDF goes through `typst-pdf` (see `pdf.rs`) and needs the fonts in /usr/share/fonts.
#![allow(
    clippy::collapsible_if,
    clippy::needless_range_loop,
    clippy::type_complexity
)]

mod docx;
mod pdf;
mod pptx;
mod xlsx;

use pikko_doc::{Body, Container, DocError};
use std::fmt;
use std::io::{Cursor, Write};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Docx,
    Xlsx,
    Pptx,
    Pdf,
}

impl Format {
    pub fn parse(s: &str) -> Option<Format> {
        match s.to_ascii_lowercase().as_str() {
            "docx" => Some(Format::Docx),
            "xlsx" => Some(Format::Xlsx),
            "pptx" => Some(Format::Pptx),
            "pdf" => Some(Format::Pdf),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Docx => "docx",
            Format::Xlsx => "xlsx",
            Format::Pptx => "pptx",
            Format::Pdf => "pdf",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportOptions {
    /// Days since 1970-01-01; feeds the formula engine so `TODAY()` is reproducible.
    pub today_days: i32,
}

/// Every message is plain words, fit to show a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportError {
    Unsupported(String),
    Invalid(DocError),
    Backend(String),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExportError::Unsupported(why) => write!(f, "{why}"),
            ExportError::Invalid(e) => write!(f, "{e}"),
            ExportError::Backend(why) => write!(f, "The file could not be made: {why}."),
        }
    }
}

impl std::error::Error for ExportError {}

impl From<DocError> for ExportError {
    fn from(e: DocError) -> Self {
        ExportError::Invalid(e)
    }
}

/// Validate, then export. The container is never changed.
pub fn export(c: &Container, fmt: Format, o: &ExportOptions) -> Result<Vec<u8>, ExportError> {
    pikko_doc::validate(c)?;
    match (fmt, &c.body) {
        (Format::Docx, Body::Doc(d)) => docx::write(c, d),
        (Format::Xlsx, Body::Sheet(w)) => xlsx::write(w, o.today_days),
        (Format::Pptx, Body::Deck(_)) => pptx::pptx(c),
        (Format::Pptx, _) => Err(ExportError::Unsupported(
            "Only presentations can be saved as PowerPoint files.".into(),
        )),
        (Format::Pdf, _) => pdf::pdf(c, o),
        (Format::Docx, _) => Err(ExportError::Unsupported(
            "Only documents can be saved as Word files.".into(),
        )),
        (Format::Xlsx, _) => Err(ExportError::Unsupported(
            "Only spreadsheets can be saved as Excel files.".into(),
        )),
    }
}

// ---------- shared helpers for both writers ----------

/// Escape text for an XML text node or a double-quoted attribute. Characters that XML 1.0 cannot
/// carry at all (most control characters) are dropped rather than written.
pub(crate) fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(ch),
            c if (c as u32) < 0x20 => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

pub(crate) const XML_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

/// A zip package written with fixed entry dates, in the order parts are added.
pub(crate) struct Package {
    zip: zip::ZipWriter<Cursor<Vec<u8>>>,
}

impl Package {
    pub(crate) fn new() -> Package {
        Package {
            zip: zip::ZipWriter::new(Cursor::new(Vec::new())),
        }
    }

    pub(crate) fn add(&mut self, name: &str, bytes: &[u8]) -> Result<(), ExportError> {
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default());
        let fail = |_| ExportError::Backend("the file cannot be packed".into());
        self.zip.start_file(name, opts).map_err(fail)?;
        self.zip
            .write_all(bytes)
            .map_err(|_| ExportError::Backend("the file cannot be packed".into()))
    }

    pub(crate) fn add_xml(&mut self, name: &str, xml: &str) -> Result<(), ExportError> {
        self.add(name, format!("{XML_HEAD}{xml}").as_bytes())
    }

    pub(crate) fn finish(self) -> Result<Vec<u8>, ExportError> {
        let cur = self
            .zip
            .finish()
            .map_err(|_| ExportError::Backend("the file cannot be packed".into()))?;
        Ok(cur.into_inner())
    }
}

/// The package-level parts both formats share: core properties (title only, no dates) and the
/// root relationships naming the main part.
pub(crate) fn root_rels(main_part: &str) -> String {
    format!(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"{main_part}\"/>\
<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>\
</Relationships>"
    )
}

pub(crate) fn core_props(title: &str) -> String {
    let t = if title.is_empty() {
        String::new()
    } else {
        format!("<dc:title>{}</dc:title>", esc(title))
    };
    format!(
        "<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" \
xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">{t}</cp:coreProperties>"
    )
}

pub(crate) const CT_CORE: &str = "<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>";
