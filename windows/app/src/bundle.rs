//! Finding what could come along, and writing the bundle. Reading only: the
//! Windows files are copied, never moved, changed or deleted. Browser
//! password stores and the Windows credential vault are never copied
//! (`is_forbidden`), and a Wi-Fi password goes only with its own tick.

use crate::bridge::{BundleTarget, Pick};
use crate::host::{Discovery, Drive, FolderFound, Mode, Progress};
use crate::ps;
use pikko_migrate::manifest::{self, Browser, FolderKind, Item, Manifest, MANIFEST_VERSION};
use pikko_migrate::programs::Program;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::fs::MetadataExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub const BUNDLE_DIR: &str = "PikkoBundle";
const SPARE_MB: u64 = 512;

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

/// OneDrive placeholders that are not on this PC yet: reading them would
/// start a download, so they are skipped (and counted).
fn cloud_only(_meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        const OFFLINE: u32 = 0x1000;
        const RECALL_ON_OPEN: u32 = 0x4_0000;
        const RECALL_ON_DATA: u32 = 0x40_0000;
        return _meta.file_attributes() & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA) != 0;
    }
    #[cfg(not(windows))]
    false
}

fn is_link(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        return meta.file_attributes() & 0x400 != 0; // reparse point
    }
    #[cfg(not(windows))]
    false
}

/// Every plain file under `root`: `(path, rel with '/')`. Links, cloud-only
/// placeholders and forbidden names are left out; `skipped` counts them.
fn walk(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, String, u64)>, skipped: &mut u64) {
    let Ok(rd) = fs::read_dir(dir) else {
        *skipped += 1;
        return;
    };
    for e in rd.flatten() {
        let path = e.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            *skipped += 1;
            continue;
        };
        let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        if is_link(&meta) || manifest::is_forbidden(&rel) {
            *skipped += 1;
        } else if meta.is_dir() {
            walk(root, &path, out, skipped);
        } else if meta.is_file() {
            if cloud_only(&meta) {
                *skipped += 1;
            } else {
                out.push((path, rel, meta.len()));
            }
        }
    }
}

fn measure(dir: &Path) -> (u64, u64) {
    let (mut v, mut skipped) = (Vec::new(), 0);
    walk(dir, dir, &mut v, &mut skipped);
    (v.iter().map(|f| f.2).sum(), v.len() as u64)
}

const KNOWN_FOLDERS: &str = r#"
$s = New-Object -ComObject Shell.Application
$o = [ordered]@{
  Documents = [Environment]::GetFolderPath('MyDocuments')
  Desktop = [Environment]::GetFolderPath('Desktop')
  Pictures = [Environment]::GetFolderPath('MyPictures')
  Music = [Environment]::GetFolderPath('MyMusic')
  Videos = [Environment]::GetFolderPath('MyVideos')
  Downloads = $s.NameSpace('shell:Downloads').Self.Path
}
ConvertTo-Json -InputObject $o -Compress
"#;

const PRINTERS: &str = r#"
$n = @(Get-Printer | Where-Object { $_.Name -notmatch 'PDF|XPS|OneNote|Fax' } | ForEach-Object { $_.Name })
ConvertTo-Json -InputObject $n -Compress
"#;

const PROGRAMS: &str = r#"
$k = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*', 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*', 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
$p = @(Get-ItemProperty $k -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -and -not $_.SystemComponent -and -not $_.ParentKeyName } | ForEach-Object { [ordered]@{ name = [string]$_.DisplayName; publisher = [string]$_.Publisher } })
ConvertTo-Json -InputObject $p -Compress
"#;

const VOLUMES: &str = r#"
$sys = (Get-Partition -DriveLetter C).DiskNumber
$parts = @{}
Get-Partition | Where-Object { $_.DriveLetter } | ForEach-Object { $parts[[string]$_.DriveLetter] = $_.DiskNumber }
$v = @(Get-Volume | Where-Object { $_.DriveLetter -and ($_.DriveType -eq 'Fixed' -or $_.DriveType -eq 'Removable') -and ($_.FileSystem -in 'NTFS', 'exFAT', 'FAT32') } | ForEach-Object {
  [ordered]@{ letter = [string]$_.DriveLetter; label = [string]$_.FileSystemLabel; free_mb = [int64]($_.SizeRemaining / 1MB); on_system_disk = ($parts[[string]$_.DriveLetter] -eq $sys) }
})
ConvertTo-Json -InputObject $v -Compress
"#;

fn browsers(local: &Path, appdata: &Path) -> Vec<(Browser, PathBuf)> {
    let mut out = Vec::new();
    let edge = local.join("Microsoft/Edge/User Data/Default/Bookmarks");
    if edge.is_file() {
        out.push((Browser::Edge, edge));
    }
    let chrome = local.join("Google/Chrome/User Data/Default/Bookmarks");
    if chrome.is_file() {
        out.push((Browser::Chrome, chrome));
    }
    // Firefox keeps bookmarks inside `places.sqlite` next to the browsing
    // history, so only its own bookmark backups are used (newest one).
    if let Ok(profiles) = fs::read_dir(appdata.join("Mozilla/Firefox/Profiles")) {
        let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
        for p in profiles.flatten() {
            let Ok(files) = fs::read_dir(p.path().join("bookmarkbackups")) else { continue };
            for f in files.flatten() {
                let name = f.file_name().to_string_lossy().to_string();
                if !name.ends_with(".jsonlz4") {
                    continue;
                }
                if let Ok(t) = f.metadata().and_then(|m| m.modified())
                    && best.as_ref().is_none_or(|(b, _)| t > *b)
                {
                    best = Some((t, f.path()));
                }
            }
        }
        if let Some((_, path)) = best {
            out.push((Browser::Firefox, path));
        }
    }
    out
}

fn browser_dir(b: Browser) -> &'static str {
    match b {
        Browser::Edge => "edge",
        Browser::Chrome => "chrome",
        Browser::Firefox => "firefox",
    }
}

/// Wi-Fi names, read by exporting without passwords into a folder of ours
/// that is deleted straight after.
fn wifi_names() -> Vec<String> {
    let tmp = std::env::temp_dir().join("pikko-wifi-names");
    let _ = fs::remove_dir_all(&tmp);
    if fs::create_dir_all(&tmp).is_err() {
        return vec![];
    }
    let ok = netsh(&["wlan", "export", "profile", "key=none", &format!("folder={}", tmp.display())]);
    let mut names = Vec::new();
    if ok && let Ok(rd) = fs::read_dir(&tmp) {
        for f in rd.flatten() {
            if let Ok(text) = fs::read_to_string(f.path())
                && let Some(n) = xml_name(&text)
            {
                names.push(n);
            }
        }
    }
    let _ = fs::remove_dir_all(&tmp);
    names.sort();
    names.dedup();
    names
}

/// The profile name: the first `<name>` element.
fn xml_name(xml: &str) -> Option<String> {
    let a = xml.find("<name>")? + 6;
    let b = xml[a..].find("</name>")? + a;
    let raw = &xml[a..b];
    Some(raw.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'"))
}

/// `netsh` started directly with a fixed argument list (no shell).
fn netsh(args: &[&str]) -> bool {
    let mut c = Command::new("netsh");
    c.args(args);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    c.output().map(|o| o.status.success()).unwrap_or(false)
}

pub fn discover() -> Discovery {
    let profile = env_path("USERPROFILE");
    let local = env_path("LOCALAPPDATA");
    let appdata = env_path("APPDATA");
    let mut d = Discovery { user: std::env::var("USERNAME").unwrap_or_default(), ..Default::default() };

    if let (Some(profile), Ok(v)) = (&profile, ps::json(KNOWN_FOLDERS)) {
        for (kind, key) in [
            (FolderKind::Documents, "Documents"),
            (FolderKind::Desktop, "Desktop"),
            (FolderKind::Pictures, "Pictures"),
            (FolderKind::Music, "Music"),
            (FolderKind::Videos, "Videos"),
            (FolderKind::Downloads, "Downloads"),
        ] {
            // Only folders inside the person's own profile are offered.
            let Some(p) = v.get(key).and_then(|x| x.as_str()).map(PathBuf::from) else { continue };
            if p.is_dir() && p.starts_with(profile) {
                let (bytes, files) = measure(&p);
                d.folders.push(FolderFound { kind, path: p, bytes, files });
            }
        }
    }
    if let (Some(local), Some(appdata)) = (&local, &appdata) {
        d.bookmark_files = browsers(local, appdata);
        d.browsers = d.bookmark_files.iter().map(|(b, _)| *b).collect();
        let wp = appdata.join("Microsoft/Windows/Themes/TranscodedWallpaper");
        d.wallpaper = wp.is_file().then_some(wp);
        let fonts = local.join("Microsoft/Windows/Fonts");
        d.fonts = fonts.is_dir().then_some(fonts);
    }
    d.wifi = wifi_names();
    d.printers = ps::json(PRINTERS)
        .map(|v| ps::list(v).into_iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    d.programs = ps::json(PROGRAMS)
        .map(|v| {
            ps::list(v)
                .into_iter()
                .filter_map(|x| {
                    let name = x.get("name")?.as_str()?.trim().to_string();
                    let publisher = x.get("publisher").and_then(|p| p.as_str()).map(str::trim).filter(|p| !p.is_empty()).map(String::from);
                    (!name.is_empty()).then_some(Program { name, publisher })
                })
                .collect()
        })
        .unwrap_or_default();
    d
}

/// Where a bundle may go. Replace wipes the whole system disk, so nothing on
/// it is offered. Beside also allows a folder on C: itself.
pub fn targets(mode: Mode) -> Vec<(Drive, BundleTarget)> {
    let Ok(v) = ps::json(VOLUMES) else { return vec![] };
    let mut out = Vec::new();
    for x in ps::list(v) {
        let Some(letter) = x.get("letter").and_then(|l| l.as_str()).filter(|l| l.len() == 1 && l.chars().all(|c| c.is_ascii_alphabetic())) else {
            continue;
        };
        let letter = letter.to_ascii_uppercase();
        let on_system = x.get("on_system_disk").and_then(|b| b.as_bool()).unwrap_or(true);
        let free_mb = x.get("free_mb").and_then(|n| n.as_u64()).unwrap_or(0);
        let label = x.get("label").and_then(|l| l.as_str()).unwrap_or("").to_string();
        // Replace wipes the whole system disk: nothing on it is offered.
        if on_system && mode == Mode::Replace {
            continue;
        }
        let shown = if letter == "C" {
            format!("This PC (C:), in a folder named {BUNDLE_DIR}")
        } else if label.is_empty() {
            format!("Drive {letter}:")
        } else {
            format!("{label} ({letter}:)")
        };
        out.push((
            Drive { label: shown, free_mb },
            BundleTarget { drive: letter.clone(), root: PathBuf::from(format!("{letter}:\\{BUNDLE_DIR}")) },
        ));
    }
    out
}

fn copy_file(src: &Path, dst: &Path) -> bool {
    if let Some(parent) = dst.parent()
        && fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    fs::copy(src, dst).is_ok()
}

struct Meter<'a> {
    total: u64,
    done: u64,
    skipped: u64,
    progress: &'a dyn Fn(Progress),
}

impl Meter<'_> {
    fn add(&mut self, n: u64) {
        self.done += n;
        (self.progress)(Progress { phase: "bundle", done: self.done, total: self.total });
    }
}

/// Writes the bundle: files first, `manifest.json` last (so a bundle that has
/// a manifest is a finished one), then checks it.
pub fn write(
    target: &BundleTarget,
    picks: &[Pick],
    d: &Discovery,
    free_mb: u64,
    progress: &dyn Fn(Progress),
) -> Result<String, String> {
    let root = &target.root;
    if root.join("manifest.json").exists() {
        return Err(format!("A bundle is already in the {BUNDLE_DIR} folder on that drive. Rename or move it first, so nothing is overwritten."));
    }

    // What will be copied, worked out before anything is written.
    let mut files: Vec<(PathBuf, PathBuf, u64)> = Vec::new(); // (from, to relative to root, bytes)
    let mut items: Vec<Item> = Vec::new();
    let mut skipped = 0u64;
    for pick in picks {
        match pick {
            Pick::Folder(kind) => {
                let Some(f) = d.folders.iter().find(|f| f.kind == *kind) else { continue };
                let (mut list, mut sk) = (Vec::new(), 0);
                walk(&f.path, &f.path, &mut list, &mut sk);
                skipped += sk;
                let dir = format!("files/{kind:?}");
                let (mut bytes, mut count) = (0, 0);
                for (from, rel, len) in list {
                    bytes += len;
                    count += 1;
                    files.push((from, PathBuf::from(format!("{dir}/{rel}")), len));
                }
                items.push(Item::Folder { kind: *kind, rel: dir, bytes, files: count });
            }
            Pick::Bookmarks(b) => {
                let Some((_, from)) = d.bookmark_files.iter().find(|(x, _)| x == b) else { continue };
                let name = from.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let rel = format!("bookmarks/{}/{name}", browser_dir(*b));
                let len = fs::metadata(from).map(|m| m.len()).unwrap_or(0);
                files.push((from.clone(), PathBuf::from(&rel), len));
                items.push(Item::Bookmarks { browser: *b, rel });
            }
            Pick::Wallpaper => {
                if let Some(from) = &d.wallpaper {
                    let rel = "wallpaper/wallpaper.jpg".to_string();
                    let len = fs::metadata(from).map(|m| m.len()).unwrap_or(0);
                    files.push((from.clone(), PathBuf::from(&rel), len));
                    items.push(Item::Wallpaper { rel });
                }
            }
            Pick::Fonts => {
                if let Some(dir) = &d.fonts {
                    let (mut list, mut sk) = (Vec::new(), 0);
                    walk(dir, dir, &mut list, &mut sk);
                    skipped += sk;
                    for (from, rel, len) in list {
                        files.push((from, PathBuf::from(format!("fonts/{rel}")), len));
                    }
                    items.push(Item::Fonts { rel: "fonts".into() });
                }
            }
            Pick::Printers => {
                items.extend(d.printers.iter().map(|n| Item::Printer { name: n.clone() }));
            }
            Pick::Wifi(_) | Pick::WifiPasswords | Pick::Programs => {}
        }
    }
    let total: u64 = files.iter().map(|f| f.2).sum();
    let have = free_mb.saturating_sub(SPARE_MB) * 1024 * 1024;
    if total > have {
        return Err(format!(
            "There is not enough room on that drive: the bundle needs about {} GB and it has about {} GB free. Choose another drive or bring less.",
            total.div_ceil(1 << 30),
            have >> 30
        ));
    }

    fs::create_dir_all(root).map_err(|_| "The bundle folder could not be made on that drive.".to_string())?;
    let mut meter = Meter { total, done: 0, skipped, progress };
    for (from, rel, len) in &files {
        if copy_file(from, &root.join(rel)) {
            meter.add(*len);
        } else {
            meter.skipped += 1;
        }
    }

    // Wi-Fi: one profile at a time, exported by Windows; a password only with its own tick.
    let with_passwords = picks.contains(&Pick::WifiPasswords);
    for pick in picks {
        let Pick::Wifi(name) = pick else { continue };
        if !d.wifi.contains(name) {
            continue;
        }
        let n = items.iter().filter(|i| matches!(i, Item::WifiProfile { .. })).count();
        let stage = root.join("wifi").join(format!(".stage{n}"));
        let _ = fs::create_dir_all(&stage);
        let ok = netsh(&[
            "wlan",
            "export",
            "profile",
            &format!("name={name}"),
            if with_passwords { "key=clear" } else { "key=none" },
            &format!("folder={}", stage.display()),
        ]);
        let exported = fs::read_dir(&stage).ok().and_then(|mut r| r.find_map(|e| e.ok())).map(|e| e.path());
        if let (true, Some(file)) = (ok, exported) {
            let rel = format!("wifi/{n}.xml");
            if fs::rename(&file, root.join(&rel)).is_ok() {
                items.push(Item::wifi(name, with_passwords, &rel));
            } else {
                meter.skipped += 1;
            }
        } else {
            meter.skipped += 1;
        }
        let _ = fs::remove_dir_all(&stage);
    }

    let programs = if picks.contains(&Pick::Programs) { d.programs.clone() } else { vec![] };
    let m = Manifest {
        version: MANIFEST_VERSION,
        created_unix: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|t| t.as_secs()).unwrap_or(0),
        windows_user: d.user.clone(),
        items,
        programs,
    };
    // Check the finished folder before the manifest marks it complete.
    m.validate().map_err(|e| e.to_string())?;
    manifest::verify_bundle(root, &m).map_err(|e| e.to_string())?;
    m.save(&root.join("manifest.json")).map_err(|e| e.to_string())?;

    let extra = if meter.skipped > 0 {
        format!(" {} item(s) could not be copied (in use, online-only, or links) and were left out.", meter.skipped)
    } else {
        String::new()
    };
    Ok(format!("Your things are saved in the {BUNDLE_DIR} folder. Nothing was moved or deleted on Windows.{extra}"))
}
