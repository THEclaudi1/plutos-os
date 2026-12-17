//! Which installed app a window belongs to: a window's Wayland `app_id` →
//! a `.desktop` entry, so the dock and the menu bar can show its icon and
//! name.
//!
//! The answer is always the id of an entry in the given list (desktop ids
//! the host read itself); nothing is ever built from the window's app id,
//! so a hostile app id cannot name a path or a made-up desktop id.

/// One installed app, as read from its `.desktop` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppEntry {
    /// The desktop id (`org.gnome.Nautilus.desktop`, `firefox_firefox.desktop`).
    pub id: String,
    /// `Name=`, as shown.
    pub name: String,
    /// `StartupWMClass=`, when the entry has one.
    pub wm_class: Option<String>,
}

/// The desktop id for a window's `app_id`, or `None` when no entry fits.
/// Tried in order, the first entry in `apps` winning at each step:
/// 1. the exact id `<app_id>.desktop`;
/// 2. `StartupWMClass` equal to the app id, ignoring case;
/// 3. the app id's last dotted segment as the id (`org.inkscape.Inkscape`
///    → `inkscape.desktop`), ignoring case;
/// 4. snap's `<name>_<name>.desktop` (`firefox` → `firefox_firefox.desktop`),
///    for the app id and for its last segment, ignoring case.
pub fn match_app(app_id: &str, apps: &[AppEntry]) -> Option<String> {
    let app_id = app_id.trim();
    if app_id.is_empty() {
        return None;
    }
    let found =
        |hit: &dyn Fn(&AppEntry) -> bool| apps.iter().find(|a| hit(a)).map(|a| a.id.clone());
    let stem = |a: &AppEntry| a.id.strip_suffix(".desktop").map(str::to_owned);

    // 1. Exact.
    if let Some(id) = found(&|a| stem(a).as_deref() == Some(app_id)) {
        return Some(id);
    }
    // 2. StartupWMClass.
    if let Some(id) = found(&|a| {
        a.wm_class
            .as_deref()
            .is_some_and(|c| !c.is_empty() && eq_ci(c, app_id))
    }) {
        return Some(id);
    }
    // 3. The last dotted segment (the whole id when it has no dot).
    let last = app_id.rsplit('.').next().unwrap_or(app_id);
    if last.is_empty() {
        return None;
    }
    if let Some(id) = found(&|a| stem(a).is_some_and(|s| eq_ci(&s, last))) {
        return Some(id);
    }
    // 4. Snap: <name>_<name>.desktop.
    for name in [app_id, last] {
        if let Some(id) = found(&|a| {
            stem(a).is_some_and(|s| {
                s.split_once('_')
                    .is_some_and(|(x, y)| x == y && eq_ci(x, name))
            })
        }) {
            return Some(id);
        }
    }
    None
}

fn eq_ci(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}
