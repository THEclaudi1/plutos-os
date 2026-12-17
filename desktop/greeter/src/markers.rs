//! The crash notice's bookkeeping. `pikko-session` writes
//! `/run/pikko-greeter/started-<uid>` when a session starts and removes it
//! when labwc ends cleanly (`/run` is a tmpfs, so a power cut clears it and
//! only a crash within a boot leaves one). The greeter shows
//! `CRASH_NOTICE` once per marker: what it has shown is kept in
//! `/var/lib/pikko-greeter/acked.json` as `{ "<uid>": <mtime> }`.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use pikko_signin_core::crash::{CRASH_NOTICE, Marker, crash_notice};

const RUN_DIR: &str = "/run/pikko-greeter";
const STATE_DIR: &str = "/var/lib/pikko-greeter";
const ACKED: &str = "acked.json";

/// Where the session markers are. Test builds may name another folder.
pub fn run_dir() -> PathBuf {
    #[cfg(feature = "test-hooks")]
    if let Some(d) = std::env::var_os("PIKKO_GREETER_RUN_DIR").filter(|v| !v.is_empty()) {
        return d.into();
    }
    PathBuf::from(RUN_DIR)
}

/// Where acknowledgements are kept. Test builds may name another folder.
pub fn state_dir() -> PathBuf {
    #[cfg(feature = "test-hooks")]
    if let Some(d) = std::env::var_os("PIKKO_GREETER_STATE_DIR").filter(|v| !v.is_empty()) {
        return d.into();
    }
    PathBuf::from(STATE_DIR)
}

/// The `started-<uid>` files in `dir` (plain files only; anything else, or a
/// name that is not exactly that, is ignored), each with its modified time in
/// whole seconds. A missing folder is no markers.
pub fn read(dir: &Path) -> Vec<Marker> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let name = e.file_name();
        let Some(uid) = name
            .to_str()
            .and_then(|n| n.strip_prefix("started-"))
            .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(meta) = fs::symlink_metadata(e.path()) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        out.push(Marker { uid, mtime });
    }
    out.sort_by_key(|m| (m.uid, m.mtime));
    out
}

/// What was shown already; a missing or unreadable file is nothing shown.
pub fn load_acked(dir: &Path) -> BTreeMap<u32, u64> {
    fs::read_to_string(dir.join(ACKED))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save_acked(dir: &Path, acked: &BTreeMap<u32, u64>) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{ACKED}.tmp"));
    fs::write(&tmp, serde_json::to_string(acked).unwrap_or_default())?;
    fs::rename(tmp, dir.join(ACKED))
}

/// The crash notice to show now, if there is a marker nobody has seen it for
/// (no live session for that person). Showing it is recorded at once, so it
/// appears once per marker.
pub fn notice(markers: &[Marker], live_uids: &[u32], state: &Path) -> Option<String> {
    let mut acked = load_acked(state);
    let (uid, mtime) = crash_notice(markers, live_uids, &acked)?;
    acked.insert(uid, mtime);
    if let Err(e) = save_acked(state, &acked) {
        eprintln!("pikko-greeter: crash notice not recorded: {e}");
    }
    Some(CRASH_NOTICE.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("pikko-greeter-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn reads_only_started_files_of_a_uid() {
        let d = temp("markers");
        fs::write(d.join("started-1000"), "").unwrap();
        fs::write(d.join("started-"), "").unwrap();
        fs::write(d.join("started-abc"), "").unwrap();
        fs::write(d.join("started-1001x"), "").unwrap();
        fs::write(d.join("other"), "").unwrap();
        fs::create_dir(d.join("started-1002")).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", d.join("started-1003")).unwrap();
        let m = read(&d);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].uid, 1000);
        assert!(m[0].mtime > 0);
        assert!(read(&d.join("missing")).is_empty());
    }

    #[test]
    fn the_notice_shows_once_per_marker() {
        let state = temp("state");
        let marker = [Marker {
            uid: 1000,
            mtime: 500,
        }];
        assert_eq!(notice(&marker, &[], &state).as_deref(), Some(CRASH_NOTICE));
        assert_eq!(notice(&marker, &[], &state), None, "already shown");
        // A newer marker (another crash) shows again.
        let newer = [Marker {
            uid: 1000,
            mtime: 900,
        }];
        assert_eq!(notice(&newer, &[], &state).as_deref(), Some(CRASH_NOTICE));
    }

    #[test]
    fn a_live_session_means_no_notice() {
        let state = temp("live");
        let marker = [Marker {
            uid: 1000,
            mtime: 500,
        }];
        assert_eq!(notice(&marker, &[1000], &state), None);
        assert!(
            load_acked(&state).is_empty(),
            "nothing was shown, nothing recorded"
        );
    }

    #[test]
    fn garbage_acked_file_is_nothing_shown() {
        let state = temp("garbage");
        fs::write(state.join(ACKED), "{not json").unwrap();
        assert!(load_acked(&state).is_empty());
    }
}
