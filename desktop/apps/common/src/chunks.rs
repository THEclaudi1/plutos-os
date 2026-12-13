//! Chunked uploads: how anything over the 64 KB bridge cap goes up (a
//! document body).
//!
//! `begin(total, cap)` opens an upload, `put` adds chunks in order, `finish`
//! hands back the whole text. Every limit is checked before bytes are kept,
//! and a refused call discards that upload, so a half-built body is never
//! used: chunks arrive in order, each at most [`MAX_CHUNK_BYTES`], the total at
//! most `cap` ([`DOCUMENT_CAP`] for documents), at most [`MAX_OPEN`] uploads
//! at once, and an upload idle for [`IDLE`] is dropped.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The most one chunk may carry, in bytes.
pub const MAX_CHUNK_BYTES: usize = 48 * 1024;
/// The most a document body may be, in bytes.
pub const DOCUMENT_CAP: usize = 5 * 1024 * 1024;
/// Uploads open at once.
pub const MAX_OPEN: usize = 4;
/// How long an upload may sit with no chunk before it is dropped.
pub const IDLE: Duration = Duration::from_secs(60);

/// Host-issued, a plain number on the wire (`u32`; no u64 in a call).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UploadId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkError {
    /// `total` is over the cap (or zero); nothing was opened.
    OverCap,
    /// Four uploads are already open.
    TooManyUploads,
    /// No such upload (never opened, finished, refused or expired).
    Unknown,
    /// `seq` was not the next one; the upload is discarded.
    OutOfOrder,
    /// A chunk over 48 KB; the upload is discarded.
    ChunkTooLarge,
    /// More text than `begin` promised; the upload is discarded.
    OverTotal,
    /// `finish` before all of `total` arrived; the upload is discarded.
    Incomplete,
}

impl ChunkError {
    /// Plain words for the person.
    pub fn words(&self) -> &'static str {
        match self {
            ChunkError::OverCap => "That document is too big to open or save.",
            ChunkError::TooManyUploads => {
                "Plutos is busy saving other documents. Try again in a moment."
            }
            ChunkError::Unknown => "That save took too long and was stopped. Try again.",
            ChunkError::OutOfOrder
            | ChunkError::ChunkTooLarge
            | ChunkError::OverTotal
            | ChunkError::Incomplete => {
                "That save didn't arrive whole, so nothing was changed. Try again."
            }
        }
    }
}

impl std::fmt::Display for ChunkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.words())
    }
}

impl std::error::Error for ChunkError {}

struct Upload {
    total: usize,
    next_seq: u32,
    text: String,
    last: Instant,
}

pub struct Assembler {
    uploads: HashMap<UploadId, Upload>,
    next_id: u32,
    idle: Duration,
}

impl Default for Assembler {
    fn default() -> Self {
        Assembler::new()
    }
}

impl Assembler {
    pub fn new() -> Assembler {
        Assembler {
            uploads: HashMap::new(),
            next_id: 1,
            idle: IDLE,
        }
    }

    /// An assembler with another idle limit (tests); `new()` uses [`IDLE`].
    pub fn with_idle(idle: Duration) -> Assembler {
        Assembler {
            idle,
            ..Assembler::new()
        }
    }

    /// How many uploads are open (after dropping the idle ones).
    pub fn open_count(&mut self) -> usize {
        self.expire(Instant::now());
        self.uploads.len()
    }

    fn expire(&mut self, now: Instant) {
        let idle = self.idle;
        self.uploads
            .retain(|_, u| now.saturating_duration_since(u.last) < idle);
    }

    /// Opens an upload of exactly `total` bytes. Refused, with nothing kept,
    /// when `total` is zero or over `cap`, or four uploads are open.
    pub fn begin(&mut self, total: usize, cap: usize) -> Result<UploadId, ChunkError> {
        let now = Instant::now();
        self.expire(now);
        if total == 0 || total > cap {
            return Err(ChunkError::OverCap);
        }
        if self.uploads.len() >= MAX_OPEN {
            return Err(ChunkError::TooManyUploads);
        }
        let id = UploadId(self.next_id);
        self.next_id = self.next_id.wrapping_add(1).max(1);
        // The text grows as chunks arrive; nothing is reserved up front, so
        // a promise of 5 MiB costs nothing until it is kept.
        self.uploads.insert(
            id,
            Upload {
                total,
                next_seq: 0,
                text: String::new(),
                last: now,
            },
        );
        Ok(id)
    }

    /// Adds chunk number `seq` (the first is 0). Any refusal discards the upload.
    pub fn put(&mut self, id: UploadId, seq: u32, text: &str) -> Result<(), ChunkError> {
        let now = Instant::now();
        self.expire(now);
        let Some(up) = self.uploads.get_mut(&id) else {
            return Err(ChunkError::Unknown);
        };
        let problem = if seq != up.next_seq {
            Some(ChunkError::OutOfOrder)
        } else if text.len() > MAX_CHUNK_BYTES {
            Some(ChunkError::ChunkTooLarge)
        } else if up.text.len() + text.len() > up.total {
            Some(ChunkError::OverTotal)
        } else {
            None
        };
        if let Some(e) = problem {
            self.uploads.remove(&id);
            return Err(e);
        }
        up.text.push_str(text);
        up.next_seq += 1;
        up.last = now;
        Ok(())
    }

    /// The whole text, once exactly `total` bytes have arrived. The upload is
    /// closed either way.
    pub fn finish(&mut self, id: UploadId) -> Result<String, ChunkError> {
        self.expire(Instant::now());
        let Some(up) = self.uploads.remove(&id) else {
            return Err(ChunkError::Unknown);
        };
        if up.text.len() != up.total {
            return Err(ChunkError::Incomplete);
        }
        Ok(up.text)
    }

    /// Drops an upload (the window closed, or the person cancelled).
    pub fn abort(&mut self, id: UploadId) {
        self.uploads.remove(&id);
    }
}
