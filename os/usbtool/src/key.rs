//! The public key that release images are checked against.
//!
//! `build.rs` embeds the base64 line of `os/keys/pikko-image.pub` when that file exists.
//! Until the founder's key chore is done there is no key, and every image is refused
//! (fail closed). Tests use throwaway keys through `verify_with_key`.

use crate::verify::VerifyError;
use minisign_verify::PublicKey;

/// The embedded release key, as base64 (the second line of the `.pub` file).
pub const EMBEDDED_B64: Option<&str> = option_env!("PIKKO_IMAGE_PUBKEY_B64");

pub fn release_key() -> Result<PublicKey, VerifyError> {
    parse_key(EMBEDDED_B64)
}

pub fn parse_key(b64: Option<&str>) -> Result<PublicKey, VerifyError> {
    let b64 = b64.ok_or(VerifyError::NoKey)?;
    PublicKey::from_base64(b64.trim()).map_err(|_| VerifyError::BadKey)
}

/// Reads a minisign public key file (comment line, then the base64 key). Test hooks only.
pub fn parse_key_file_text(text: &str) -> Result<PublicKey, VerifyError> {
    PublicKey::decode(text).map_err(|_| VerifyError::BadKey)
}
