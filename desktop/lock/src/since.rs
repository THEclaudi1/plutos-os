//! `lock-since` (R19): when the session first became covered, for the
//! "while you slept" card. `$XDG_STATE_HOME/pikko/lock-since`, content from
//! `pikko_signin_core::slept::since_file`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chrono::{Duration, NaiveDateTime};
use pikko_signin_core::slept::{parse_since, since_file};

/// `$XDG_STATE_HOME`, else `$HOME/.local/state`.
pub fn state_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("XDG_STATE_HOME").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join(".local/state")
}

pub fn path(state_dir: &Path) -> PathBuf {
    state_dir.join("pikko").join("lock-since")
}

/// Whether `content` is a valid file for `session_id` at `now`: the right
/// session, a time that parses, not in the future, not over 30 days old.
fn valid(content: &str, session_id: &str, now: NaiveDateTime) -> bool {
    if content.lines().next() != Some(session_id) {
        return false;
    }
    // An unusable time makes `parse_since` answer `now` itself, which moves
    // with `now`; a real time does not.
    parse_since(content, session_id, now)
        == parse_since(content, session_id, now + Duration::seconds(1))
}

/// Writes the file unless a valid one for this session is already there.
/// Returns whether it wrote. Atomic: a temp file in the same folder, renamed.
pub fn mark(state_dir: &Path, session_id: &str, now: NaiveDateTime) -> io::Result<bool> {
    let file = path(state_dir);
    if let Ok(content) = fs::read_to_string(&file)
        && valid(&content, session_id, now)
    {
        return Ok(false);
    }
    let dir = file.parent().unwrap_or(state_dir);
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("lock-since.tmp.{}", std::process::id()));
    fs::write(&tmp, since_file(session_id, now))?;
    fs::rename(&tmp, &file)?;
    Ok(true)
}

/// Removes the file (it is fine if there is none).
pub fn clear(state_dir: &Path) -> io::Result<()> {
    match fs::remove_file(path(state_dir)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn at(h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 1)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    }

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pikko-since-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn writes_once_and_keeps_a_valid_file() {
        let d = dir("once");
        assert!(mark(&d, "3", at(9, 0)).unwrap());
        assert!(!mark(&d, "3", at(9, 5)).unwrap());
        let got = fs::read_to_string(path(&d)).unwrap();
        assert_eq!(got, since_file("3", at(9, 0)));
        clear(&d).unwrap();
        assert!(!path(&d).exists());
        clear(&d).unwrap();
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn replaces_another_sessions_and_unreadable_files() {
        let d = dir("other");
        fs::create_dir_all(d.join("pikko")).unwrap();
        fs::write(path(&d), since_file("9", at(8, 0))).unwrap();
        assert!(mark(&d, "3", at(9, 0)).unwrap());
        assert_eq!(
            fs::read_to_string(path(&d)).unwrap(),
            since_file("3", at(9, 0))
        );
        fs::write(path(&d), "3\nnot a time\n").unwrap();
        assert!(mark(&d, "3", at(9, 1)).unwrap());
        fs::write(path(&d), "").unwrap();
        assert!(mark(&d, "3", at(9, 2)).unwrap());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_time_in_the_future_is_replaced() {
        let d = dir("future");
        fs::create_dir_all(d.join("pikko")).unwrap();
        fs::write(path(&d), since_file("3", at(23, 0))).unwrap();
        assert!(mark(&d, "3", at(9, 0)).unwrap());
        let _ = fs::remove_dir_all(&d);
    }
}
