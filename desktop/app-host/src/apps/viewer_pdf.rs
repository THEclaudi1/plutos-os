//! The Viewer's PDF side: the page's policy, the token its bytes are read
//! with, and the ranged answers that serve them.
//!
//! pdf.js runs in the page and needs to fetch bytes and its own WebAssembly,
//! so the PDF page alone (`pikko://app/viewer/pdf/…`, ruling 4) is served
//! with a wider policy, [`PDF_CSP`]. `pikko:` is a local scheme that serves
//! only embedded assets and the tokens below, so no network is reachable. No
//! `unsafe-eval` and no `unsafe-inline`: pdf.js is told not to use `eval`.
//!
//! The document is read from `pikko://app/viewer/doc/<token>`. The token is
//! issued by `ViewerPdfInfo` for the one file the window was launched with
//! (the user's own act, as for text); no other `viewer/doc/…` path answers,
//! and the page can never name a path. Each request opens the file afresh
//! with the same checks as the text side (links followed, `/proc`, `/sys` and
//! `/dev` refused, a regular file, read-only), reads only the bytes asked
//! for (at most [`MAX_SLICE`] a time, so a 100 MB file is never in memory),
//! and answers `Range` the way pdf.js asks.

use std::cell::RefCell;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk4::{gio, glib};
use pikko_app_bridge::ViewerPdfInfoReply;
use pikko_apps_core::files::display_name;
use pikko_web_host::scheme::{ByteRange, Ranged, Slice};
use serde_json::Value;
use uuid::Uuid;

use super::viewer::{CANT_OPEN, open_limited};

/// The PDF page's policy (ruling 4): local fetches and workers, WebAssembly
/// compiled, images from canvas and blobs. Every other app page keeps the
/// default.
pub const PDF_CSP: &str = "default-src pikko:; connect-src pikko:; script-src pikko: 'wasm-unsafe-eval'; worker-src pikko:; img-src pikko: blob: data:";

/// The folder of the PDF page, `pikko://app/viewer/pdf/`.
pub const PDF_PAGE: &str = "viewer/pdf";

/// A PDF over this many bytes is not opened.
pub const PDF_MAX: u64 = 100 * 1024 * 1024;
pub const PDF_TOO_BIG: &str = "That PDF is too big to open here.";

/// The most one answer carries, whatever range was asked (a server may send
/// less than asked, and pdf.js asks for the rest). A request with no `Range`
/// gets the first piece the same way.
pub const MAX_SLICE: u64 = 4 * 1024 * 1024;

/// How many documents' tokens are kept at once; the oldest goes first.
const KEEP: usize = 32;

/// Whether `key` (`viewer/<path>`) is part of the PDF page.
pub fn is_pdf_page_key(key: &str) -> bool {
    key.starts_with("viewer/pdf/")
}

/// Whether the launched file is a PDF: it is named `.pdf`, or it starts with
/// `%PDF-` within its first kilobyte.
pub fn is_pdf(raw: &Path) -> bool {
    if raw
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
    {
        return true;
    }
    let Ok((file, _, len)) = open_limited(raw, PDF_MAX, PDF_TOO_BIG) else {
        return false;
    };
    let mut head = [0u8; 1024];
    let n = file
        .read_at(&mut head, 0)
        .map(|n| n.min(len as usize))
        .unwrap_or(0);
    head[..n].windows(5).any(|w| w == b"%PDF-")
}

/// The tokens issued for PDFs, and what they stand for.
#[derive(Default)]
pub struct PdfDocs {
    /// Token to canonical path, oldest first.
    docs: RefCell<Vec<(String, PathBuf)>>,
}

impl PdfDocs {
    /// The token for `path`: the same one when it was issued before.
    fn issue(&self, path: &Path) -> String {
        let mut docs = self.docs.borrow_mut();
        if let Some((t, _)) = docs.iter().find(|(_, p)| p == path) {
            return t.clone();
        }
        // 128 random bits, in the plain characters the scheme's keys allow.
        let token = Uuid::new_v4().simple().to_string();
        if docs.len() >= KEEP {
            docs.remove(0);
        }
        docs.push((token.clone(), path.to_path_buf()));
        token
    }

    fn path_of(&self, token: &str) -> Option<PathBuf> {
        self.docs
            .borrow()
            .iter()
            .find(|(t, _)| t == token)
            .map(|(_, p)| p.clone())
    }

    /// `ViewerPdfInfo`: checks the launched file (on a worker thread) and
    /// hands the page the token to read it with.
    pub async fn info(&self, raw: PathBuf) -> Result<Value, String> {
        let (canon, size) = gio::spawn_blocking(move || {
            open_limited(&raw, PDF_MAX, PDF_TOO_BIG).map(|(_, canon, len)| (canon, len))
        })
        .await
        .map_err(|_| CANT_OPEN.to_owned())??;
        let name = canon
            .file_name()
            .map(display_name)
            .unwrap_or_else(|| "\u{FFFD}".to_owned());
        let token = self.issue(&canon);
        serde_json::to_value(ViewerPdfInfoReply { name, token, size })
            .map_err(|_| CANT_OPEN.to_owned())
    }

    /// The ranged source the scheme asks for `viewer/doc/<token>`. Any other
    /// key, or a token nobody was issued, is not answered here.
    pub fn ranged(self: &Rc<Self>) -> Ranged {
        let docs = self.clone();
        Rc::new(move |key: &str, asked: Option<ByteRange>| {
            let token = key.strip_prefix("viewer/doc/")?;
            if token.is_empty() || token.contains('/') {
                return None;
            }
            let path = docs.path_of(token)?;
            read_slice(&path, asked)
        })
    }
}

/// The bytes of `path` that `asked` names, capped at [`MAX_SLICE`]; `None`
/// when the file cannot be opened or the range starts past its end.
fn read_slice(path: &Path, asked: Option<ByteRange>) -> Option<Slice> {
    let (file, _, total) = open_limited(path, PDF_MAX, PDF_TOO_BIG).ok()?;
    let start = asked.map_or(0, |r| r.start);
    if start >= total && !(total == 0 && start == 0) {
        return None;
    }
    let last = asked
        .and_then(|r| r.end)
        .unwrap_or(u64::MAX)
        .min(total.saturating_sub(1))
        .min(start.saturating_add(MAX_SLICE - 1));
    let want = if total == 0 { 0 } else { last - start + 1 };
    let mut buf = vec![0u8; usize::try_from(want).ok()?];
    let mut got = 0;
    while got < buf.len() {
        match file.read_at(&mut buf[got..], start + got as u64) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    buf.truncate(got);
    Some(Slice {
        bytes: glib::Bytes::from_owned(buf),
        mime: "application/pdf".to_owned(),
        start,
        total,
    })
}
