//! Image verification: minisign over `SHA256SUMS`, then sha256 of the ISO.

use minisign_verify::{PublicKey, Signature};
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyError {
    /// No release key is built into this copy of the tool.
    NoKey,
    BadKey,
    /// The signature file is unreadable or does not match the checksum list.
    BadSignature,
    /// The checksum list does not name this image.
    NotListed(String),
    /// The image's checksum differs from the signed list.
    ImageDamaged,
    Io(String),
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VerifyError::NoKey => write!(
                f,
                "This copy of the tool has no Plutos signing key, so it cannot check the download."
            ),
            VerifyError::BadKey => write!(f, "The built-in signing key is damaged."),
            VerifyError::BadSignature => write!(
                f,
                "The checksum list is not signed by Plutos. Download it again and do not use this image."
            ),
            VerifyError::NotListed(n) => {
                write!(f, "The signed checksum list does not mention {n}.")
            }
            VerifyError::ImageDamaged => write!(
                f,
                "The image does not match its signed checksum. It is damaged or changed. Download it again."
            ),
            VerifyError::Io(e) => write!(f, "Could not read a file: {e}"),
        }
    }
}

impl std::error::Error for VerifyError {}

fn io(e: std::io::Error) -> VerifyError {
    VerifyError::Io(e.to_string())
}

/// Checks the ISO against the release key built into the tool.
pub fn verify(iso: &Path, sums: &Path, sig: &Path) -> Result<(), VerifyError> {
    verify_with_key(&crate::key::release_key()?, iso, sums, sig)
}

pub fn verify_with_key(
    key: &PublicKey,
    iso: &Path,
    sums: &Path,
    sig: &Path,
) -> Result<(), VerifyError> {
    let sums_bytes = std::fs::read(sums).map_err(io)?;
    let sig_text = std::fs::read_to_string(sig).map_err(io)?;
    let signature = Signature::decode(&sig_text).map_err(|_| VerifyError::BadSignature)?;
    // allow_legacy = false: only the prehashed form minisign writes by default.
    key.verify(&sums_bytes, &signature, false)
        .map_err(|_| VerifyError::BadSignature)?;

    let name = iso
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| VerifyError::Io("bad image name".into()))?;
    let want = listed_hash(&String::from_utf8_lossy(&sums_bytes), name)
        .ok_or_else(|| VerifyError::NotListed(name.to_string()))?;
    let got = sha256_file(iso).map_err(io)?;
    if got.eq_ignore_ascii_case(&want) {
        Ok(())
    } else {
        Err(VerifyError::ImageDamaged)
    }
}

/// Finds `name` in `sha256sum` output (`<hex>  <name>` or `<hex> *<name>`).
pub fn listed_hash(sums: &str, name: &str) -> Option<String> {
    for line in sums.lines() {
        let Some((hash, rest)) = line.split_once(' ') else {
            continue;
        };
        let file = rest
            .strip_prefix(' ')
            .or_else(|| rest.strip_prefix('*'))
            .unwrap_or(rest);
        if file == name && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(hash.to_string());
        }
    }
    None
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
