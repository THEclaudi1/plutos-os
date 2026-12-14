//! The greeter's user list, the one-or-many view and the switch-user menu item.

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountsUser {
    pub uid: u32,
    pub name: String,
    pub real_name: String,
    pub icon: Option<PathBuf>,
    pub locked: bool,
    pub system: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginUser {
    pub uid: u32,
    pub name: String,
    pub display: String,
    pub avatar: Option<PathBuf>,
    pub signed_in: bool,
}

const DISPLAY_MAX: usize = 64;

fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(DISPLAY_MAX)
        .collect()
}

fn display_for(real: &str, name: &str) -> String {
    let d = clean(real.trim());
    if d.trim().is_empty() { clean(name) } else { d }
}

/// `(UID_MIN, UID_MAX)` from login.defs text; Ubuntu defaults 1000 and 60000.
fn uid_range(login_defs: &str) -> (u32, u32) {
    let (mut lo, mut hi) = (1000, 60000);
    for line in login_defs.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let mut it = line.split_whitespace();
        match (it.next(), it.next().and_then(|v| v.parse::<u32>().ok())) {
            (Some("UID_MIN"), Some(v)) => lo = v,
            (Some("UID_MAX"), Some(v)) => hi = v,
            _ => {}
        }
    }
    (lo, hi)
}

fn from_passwd(passwd: &str, login_defs: &str) -> Vec<AccountsUser> {
    let (lo, hi) = uid_range(login_defs);
    passwd
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            if f.len() < 7 {
                return None;
            }
            let uid: u32 = f[2].parse().ok()?;
            let shell = f[6].trim();
            let base = shell.rsplit('/').next().unwrap_or(shell);
            if !(lo..=hi).contains(&uid) || base == "nologin" || base == "false" {
                return None;
            }
            Some(AccountsUser {
                uid,
                name: f[0].to_string(),
                real_name: f[4].split(',').next().unwrap_or("").to_string(),
                icon: None,
                locked: false,
                system: false,
            })
        })
        .collect()
}

pub fn merge_users(
    accounts: Option<Vec<AccountsUser>>,
    passwd: &str,
    login_defs: &str,
    live_uids: &[u32],
) -> Vec<LoginUser> {
    let src = accounts.unwrap_or_else(|| from_passwd(passwd, login_defs));
    let mut out: Vec<LoginUser> = src
        .into_iter()
        .filter(|u| !u.locked && !u.system)
        .map(|u| LoginUser {
            uid: u.uid,
            display: display_for(&u.real_name, &u.name),
            name: u.name,
            avatar: u.icon,
            signed_in: live_uids.contains(&u.uid),
        })
        .collect();
    out.sort_by_cached_key(|u| (u.display.to_lowercase(), u.name.clone()));
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GreeterView {
    NoUsers,
    Single(LoginUser),
    Many(Vec<LoginUser>),
}

/// `guest_enabled` is ignored in SP3 (no guest tile); the flag exists so it can be wired later.
pub fn view(mut users: Vec<LoginUser>, _guest_enabled: bool) -> GreeterView {
    match users.len() {
        0 => GreeterView::NoUsers,
        1 => GreeterView::Single(users.remove(0)),
        _ => GreeterView::Many(users),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchMode {
    Fast,
    LogOut,
}

/// The one constant the M2 run flips if fast switching is unreliable (R6).
pub const SWITCH_MODE: SwitchMode = SwitchMode::Fast;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitchItem {
    pub label: &'static str,
    pub closes_apps: bool,
}

pub fn switch_item(mode: SwitchMode, users: &[LoginUser]) -> Option<SwitchItem> {
    if users.len() < 2 {
        return None;
    }
    Some(match mode {
        SwitchMode::Fast => SwitchItem {
            label: "Switch user",
            closes_apps: false,
        },
        SwitchMode::LogOut => SwitchItem {
            label: "Log out to switch",
            closes_apps: true,
        },
    })
}
