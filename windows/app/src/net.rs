//! The image download. It runs here in Rust, only when the person presses
//! the button; the page can't make any network request. The one header sent
//! is the User-Agent `pikko-usb/<version>`.

use crate::host::{ImageFiles, Progress};
use pikko_usbtool::{Http, latest_release, user_agent};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub struct UreqHttp;

impl Http for UreqHttp {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<Vec<u8>, String> {
        let mut req = ureq::get(url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut resp = req.call().map_err(|e| e.to_string())?;
        resp.body_mut().read_to_vec().map_err(|e| e.to_string())
    }
}

/// Where the image goes: a folder of Pikko's in the person's local app data.
fn image_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(std::env::temp_dir);
    base.join("Plutos").join("image")
}

fn safe_name(n: &str) -> bool {
    !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) && !n.starts_with('.')
}

fn fetch(url: &str, dest: &Path, phase: &'static str, progress: &dyn Fn(Progress)) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("The download address was not a secure one, so nothing was downloaded.".into());
    }
    let ua = user_agent();
    let mut resp = ureq::get(url).header("User-Agent", ua.as_str()).call().map_err(|_| "The download did not work. Check the internet connection and try again.".to_string())?;
    let total = resp.body().content_length().unwrap_or(0);
    let part = dest.with_extension("part");
    let mut out = File::create(&part).map_err(|_| "The image could not be saved on this PC.".to_string())?;
    let mut rd = resp.body_mut().as_reader();
    let (mut buf, mut done, mut last) = (vec![0u8; 1 << 20], 0u64, 0u64);
    loop {
        let n = rd.read(&mut buf).map_err(|_| "The download was interrupted. Try again.".to_string())?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(|_| "The image could not be saved. Is the disk full?".to_string())?;
        done += n as u64;
        if done - last >= 4 << 20 {
            last = done;
            progress(Progress { phase, done, total });
        }
    }
    out.sync_all().map_err(|_| "The image could not be saved.".to_string())?;
    drop(out);
    fs::rename(&part, dest).map_err(|_| "The image could not be saved.".to_string())?;
    progress(Progress { phase, done, total: done });
    Ok(())
}

pub fn download(progress: &dyn Fn(Progress)) -> Result<ImageFiles, String> {
    let assets = latest_release(&UreqHttp).map_err(|_| "Could not find the latest Plutos OS image. Check the internet connection and try again.".to_string())?;
    if !safe_name(&assets.iso_name) {
        return Err("The image has an unexpected name, so nothing was downloaded.".into());
    }
    let dir = image_dir();
    fs::create_dir_all(&dir).map_err(|_| "A place for the image could not be made.".to_string())?;
    let (sums, sig, iso) = (dir.join("SHA256SUMS"), dir.join("SHA256SUMS.minisig"), dir.join(&assets.iso_name));
    fetch(&assets.sums_url, &sums, "checksums", progress)?;
    fetch(&assets.sig_url, &sig, "signature", progress)?;
    fetch(&assets.iso_url, &iso, "image", progress)?;
    Ok(ImageFiles { iso_name: assets.iso_name, iso, sums, sig })
}
