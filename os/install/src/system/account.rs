//! The account (R11). Pikko's code, not a Calamares job: `chroot <target>
//! useradd ...`, then `chroot <target> chpasswd` with `login:password` on
//! stdin. The password is in no argv, no environment variable and no file.

use super::{fail, run_ok};
use crate::stages::StageError;
use pikko_os_core::Runner;
use std::path::Path;

/// Groups a first user gets, when the image has them.
const GROUPS: [&str; 5] = ["sudo", "adm", "cdrom", "plugdev", "lpadmin"];

/// `pikko` is the live session's user, which has passwordless sudo while the
/// live system runs. An installed account never takes that name.
const LIVE_LOGIN: &str = "pikko";

pub fn valid_login(login: &str) -> bool {
    if login == LIVE_LOGIN {
        return false;
    }
    let mut cs = login.chars();
    let first_ok = cs
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_');
    first_ok
        && login.len() <= 32
        && login
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn gecos(full_name: &str, login: &str) -> String {
    let s: String = full_name
        .chars()
        .filter(|c| !matches!(c, ':' | ',' | '\n' | '\r' | '\0'))
        .collect();
    let s = s.trim();
    if s.is_empty() {
        login.to_string()
    } else {
        s.to_string()
    }
}

fn groups_present(target: &Path) -> String {
    let text = std::fs::read_to_string(target.join("etc/group")).unwrap_or_default();
    let have: Vec<&str> = text.lines().filter_map(|l| l.split(':').next()).collect();
    GROUPS
        .iter()
        .filter(|g| have.contains(g))
        .copied()
        .collect::<Vec<_>>()
        .join(",")
}

/// Make the account if it is not there, and set its password. Safe to run
/// again after a resume: the password is set every time, from the one the
/// person typed this time.
pub fn create_account(
    r: &dyn Runner,
    target: &Path,
    login: &str,
    full_name: &str,
    password: &str,
) -> Result<(), StageError> {
    if !valid_login(login) {
        return Err(fail(
            "the account name must be lower-case letters, digits, - and _, and cannot be \"pikko\" (the live session's name)",
        ));
    }
    if password.is_empty() || password.contains(['\n', '\r', '\0']) {
        return Err(fail(
            "the password is empty or has a line break, so it cannot be set",
        ));
    }
    let t = target.to_string_lossy().into_owned();
    let exists = matches!(r.run(&["chroot", &t, "getent", "passwd", login]),
        Ok(o) if o.status.success());
    if !exists {
        let name = gecos(full_name, login);
        let groups = groups_present(target);
        let mut argv = vec![
            "chroot",
            &t,
            "useradd",
            "--create-home",
            "--shell",
            "/bin/bash",
            "--comment",
            &name,
        ];
        if !groups.is_empty() {
            argv.extend(["--groups", &groups]);
        }
        argv.extend(["--", login]);
        run_ok(r, &argv, None)?;
    }
    // login:password on stdin. The first ':' ends the login, so a ':' in the
    // password is fine.
    let line = zeroize::Zeroizing::new(format!("{login}:{password}\n"));
    run_ok(r, &["chroot", &t, "chpasswd"], Some(line.as_bytes()))?;
    Ok(())
}
