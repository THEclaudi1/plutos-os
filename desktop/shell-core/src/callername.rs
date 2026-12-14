//! The name shown for the app behind a polkit request: from the caller
//! process's cgroup (a systemd app scope the shell or GNOME started) or,
//! failing that, its executable's file name. The result is outside text:
//! control characters are removed and it is capped at 64 characters. `None`
//! means the card says "An app".

use crate::appmatch::{AppEntry, match_app};

/// The most characters of a name that is shown.
pub const MAX_NAME: usize = 64;

/// `cgroup` is the caller's `/proc/<pid>/cgroup` (or just a cgroup path),
/// `exe` the target of its `/proc/<pid>/exe`.
pub fn caller_name(cgroup: &str, exe: &str, apps: &[AppEntry]) -> Option<String> {
    if let Some(name) = scope_app(cgroup, apps).and_then(|n| plain(&n)) {
        return Some(name);
    }
    let exe = exe.trim_end_matches(" (deleted)");
    let file = exe.rsplit('/').next().unwrap_or(exe);
    plain(file)
}

/// The app's name when a cgroup segment is an app scope that `apps` knows.
fn scope_app(cgroup: &str, apps: &[AppEntry]) -> Option<String> {
    cgroup
        .lines()
        // `0::/user.slice/...` (v2) or `N:name:/path` (v1): the path is last.
        .filter_map(|l| l.rsplit(':').next())
        .flat_map(|path| path.rsplit('/'))
        .filter_map(|seg| seg.strip_suffix(".scope"))
        .filter_map(|seg| seg.strip_prefix("app-"))
        .find_map(|rest| {
            // `<id>-<n>`: the last dash-separated part is a number.
            let (id, n) = rest.rsplit_once('-')?;
            if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let id = id.replace("\\x2d", "-");
            let stripped = id
                .strip_prefix("gnome-")
                .or_else(|| id.strip_prefix("flatpak-"));
            // `app-gnome-terminal-1.scope` could be either form: the
            // installed apps decide.
            stripped
                .into_iter()
                .chain(std::iter::once(id.as_str()))
                .find_map(|candidate| {
                    let entry = match_app(candidate, apps)?;
                    apps.iter().find(|a| a.id == entry).map(|a| a.name.clone())
                })
        })
}

/// Control characters out, surrounding space trimmed, at most 64 characters.
fn plain(s: &str) -> Option<String> {
    let s: String = s.chars().filter(|c| !c.is_control()).collect();
    let s: String = s.trim().chars().take(MAX_NAME).collect();
    let s = s.trim().to_owned();
    (!s.is_empty()).then_some(s)
}
