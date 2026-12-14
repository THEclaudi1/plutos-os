//! Make-USB tool: verify the image, find the stick, write it, read it back.
//! Backends: Linux (`lsblk`) and Windows (`windows.rs`). No Mac backend.

pub mod devices;
pub mod key;
pub mod verify;
#[cfg(windows)]
pub mod windows;
pub mod write;

pub use devices::{Devices, UsbDevice};
pub use verify::{VerifyError, verify};
pub use write::{Confirm, WriteError, write};

pub const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/plutos-operating-system/plutos-os/releases/latest";

/// The User-Agent: the program and its version, nothing else.
pub fn user_agent() -> String {
    format!("pikko-usb/{}", env!("CARGO_PKG_VERSION"))
}

/// A plain GET. `headers` is everything sent besides the request line.
pub trait Http {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<Vec<u8>, String>;
}

/// The three files of a published image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAssets {
    pub tag: String,
    pub iso_name: String,
    pub iso_url: String,
    pub sums_url: String,
    pub sig_url: String,
}

#[derive(serde::Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(serde::Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

/// Asks `releases/latest` (which never returns pre-releases or drafts; one is refused anyway if
/// it shows up) and picks out the ISO, `SHA256SUMS` and `SHA256SUMS.minisig`.
pub fn latest_release(client: &dyn Http) -> Result<ReleaseAssets, String> {
    let ua = user_agent();
    let body = client.get(LATEST_RELEASE_URL, &[("User-Agent", ua.as_str())])?;
    let rel: Release = serde_json::from_slice(&body)
        .map_err(|_| "The release answer was not readable.".to_string())?;
    if rel.prerelease || rel.draft {
        return Err("The newest release is not a final one.".into());
    }
    let find = |pred: &dyn Fn(&str) -> bool| rel.assets.iter().find(|a| pred(&a.name));
    let iso = find(&|n| n.starts_with("pikko-os-") && n.ends_with("-amd64.iso"))
        .ok_or("The release has no image.")?;
    let sums = find(&|n| n == "SHA256SUMS").ok_or("The release has no checksum list.")?;
    let sig = find(&|n| n == "SHA256SUMS.minisig").ok_or("The release has no signature.")?;
    Ok(ReleaseAssets {
        tag: rel.tag_name,
        iso_name: iso.name.clone(),
        iso_url: iso.browser_download_url.clone(),
        sums_url: sums.browser_download_url.clone(),
        sig_url: sig.browser_download_url.clone(),
    })
}
