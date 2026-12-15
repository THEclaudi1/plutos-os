//! The fixed 28-byte frame header.

use std::fmt;

/// The first four bytes of every frame.
pub const MAGIC: [u8; 4] = *b"PAP1";
/// The header's size in bytes.
pub const HEADER_LEN: usize = 28;
/// The schema's major version. Additive changes never bump it, so older
/// readers keep reading newer producers.
pub const SCHEMA_VERSION: u16 = 1;

/// The frame header. Little-endian on the wire: magic (4 bytes), version
/// u16, kind u16, seq u64, base_seq u64, body length u32.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub version: u16,
    /// A [`crate::FrameKind`] number; unknown kinds are skipped by readers.
    pub kind: u16,
    pub seq: u64,
    /// The seq of the frame this one applies on top of; 0 for none.
    pub base_seq: u64,
    pub body_len: u32,
}

/// Why a frame was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    /// The first four bytes are not `PAP1`, or the version is 0.
    BadMagic,
    /// The frame's schema major is newer than this reader's.
    NewerSchema(u16),
    /// Fewer bytes than the header or the header's body length.
    Truncated,
    /// The body length is over the reader's limit.
    TooBig(u32),
    /// The body is not a valid message of its kind, or breaks a limit.
    Body(String),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FrameError::BadMagic => write!(f, "not a PAP frame"),
            FrameError::NewerSchema(v) => write!(f, "PAP schema {v} is newer than this reader"),
            FrameError::Truncated => write!(f, "PAP frame is cut short"),
            FrameError::TooBig(n) => write!(f, "PAP frame body of {n} bytes is too big"),
            FrameError::Body(e) => write!(f, "bad PAP frame body: {e}"),
        }
    }
}

impl std::error::Error for FrameError {}

impl Header {
    pub fn encode(&self) -> [u8; HEADER_LEN] {
        let mut b = [0u8; HEADER_LEN];
        b[0..4].copy_from_slice(&MAGIC);
        b[4..6].copy_from_slice(&self.version.to_le_bytes());
        b[6..8].copy_from_slice(&self.kind.to_le_bytes());
        b[8..16].copy_from_slice(&self.seq.to_le_bytes());
        b[16..24].copy_from_slice(&self.base_seq.to_le_bytes());
        b[24..28].copy_from_slice(&self.body_len.to_le_bytes());
        b
    }

    /// Reads the header at the start of `bytes`; the rest is not looked at.
    pub fn decode(bytes: &[u8]) -> Result<Header, FrameError> {
        let Some(b) = bytes.first_chunk::<HEADER_LEN>() else {
            return Err(FrameError::Truncated);
        };
        if b[0..4] != MAGIC {
            return Err(FrameError::BadMagic);
        }
        let version = u16::from_le_bytes([b[4], b[5]]);
        if version == 0 {
            return Err(FrameError::BadMagic);
        }
        if version > SCHEMA_VERSION {
            return Err(FrameError::NewerSchema(version));
        }
        let u64_at = |i: usize| {
            let mut a = [0u8; 8];
            a.copy_from_slice(&b[i..i + 8]);
            u64::from_le_bytes(a)
        };
        Ok(Header {
            version,
            kind: u16::from_le_bytes([b[6], b[7]]),
            seq: u64_at(8),
            base_seq: u64_at(16),
            body_len: u32::from_le_bytes([b[24], b[25], b[26], b[27]]),
        })
    }
}
