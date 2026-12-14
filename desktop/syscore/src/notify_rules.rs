//! Notification rules (Settings, Notifications & Focus): what each app may
//! do when it posts, and when quiet hours are on. Pure: no file or bus.
//!
//! The rules are one JSON text in the setting `rules-json`
//! (`org.pikkoos.notifications`), at most [`MAX_JSON_BYTES`], naming at most
//! [`MAX_APPS`] apps by desktop id (without `.desktop`):
//!
//! ```json
//! {"apps":{"org.pikkoos.Files":{"banners":false,"sound":true}}}
//! ```
//!
//! An app with no entry has the default rule (banners and sound on). There is
//! **no** lock-screen switch, global or per app: the lock screen shows only
//! a count of what is waiting, which the lock owns. A text that is too big,
//! not written correctly, or that has a field this version does not know
//! (such as the old `on_lock_screen`) is not trusted at all: every app has
//! the default rule, and nothing is rewritten until the person changes a
//! rule.
//!
//! The shell also leaves the desktop ids of the apps that posted this
//! session in a small file ([`seen_file`]) for the page to list.

use std::collections::BTreeMap;
use std::path::PathBuf;

use chrono::NaiveTime;
use serde::{Deserialize, Serialize};

/// The most bytes of `rules-json` (and of the seen-apps file) that are read.
pub const MAX_JSON_BYTES: usize = 64 * 1024;
/// The most apps that can have a rule.
pub const MAX_APPS: usize = 200;
/// The longest desktop id, in bytes.
pub const MAX_ID_BYTES: usize = 255;

/// What one app may do. Both on is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// Show banners (off: the notification goes to history only).
    #[serde(default = "yes")]
    pub banners: bool,
    /// Play the alert sound with each banner shown.
    #[serde(default = "yes")]
    pub sound: bool,
}

fn yes() -> bool {
    true
}

impl Default for Rule {
    fn default() -> Self {
        Rule {
            banners: true,
            sound: true,
        }
    }
}

/// Every app's rule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    #[serde(default)]
    apps: BTreeMap<String, Rule>,
}

/// A desktop id with the `.desktop` ending taken off.
pub fn bare_id(id: &str) -> &str {
    id.strip_suffix(".desktop").unwrap_or(id)
}

/// Whether `id` is a plain desktop id: letters, digits, `.`, `-`, `_`.
pub fn is_plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_BYTES
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

impl Rules {
    /// The rules in `text`, or the defaults when the text is too big, not
    /// written correctly, has a field this version does not know, names too
    /// many apps or an id that is not plain.
    pub fn parse(text: &str) -> Rules {
        Rules::try_parse(text).unwrap_or_default()
    }

    /// Like [`parse`](Self::parse), but says that the text was refused.
    pub fn try_parse(text: &str) -> Result<Rules, &'static str> {
        if text.len() > MAX_JSON_BYTES {
            return Err("The notification rules are too big.");
        }
        let rules: Rules = serde_json::from_str(text)
            .map_err(|_| "The notification rules aren't written correctly.")?;
        if rules.apps.len() > MAX_APPS || rules.apps.keys().any(|k| !is_plain_id(k)) {
            return Err("The notification rules aren't written correctly.");
        }
        Ok(rules)
    }

    /// The rule for an app (its desktop id, with or without `.desktop`), or
    /// the default for one with no rule or none given.
    pub fn rule_for(&self, desktop_id: Option<&str>) -> Rule {
        desktop_id
            .and_then(|id| self.apps.get(bare_id(id)))
            .copied()
            .unwrap_or_default()
    }

    /// Gives `desktop_id` this rule. The default rule is not kept (the app
    /// goes back to having none).
    pub fn set(&mut self, desktop_id: &str, rule: Rule) -> Result<(), &'static str> {
        let id = bare_id(desktop_id);
        if !is_plain_id(id) {
            return Err("That isn't an app I can set rules for.");
        }
        if rule == Rule::default() {
            self.apps.remove(id);
            return Ok(());
        }
        if !self.apps.contains_key(id) && self.apps.len() >= MAX_APPS {
            return Err("There are too many apps with their own rules.");
        }
        self.apps.insert(id.to_owned(), rule);
        Ok(())
    }

    /// The text to store in `rules-json`.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_owned())
    }
}

/// Whether `now` is inside quiet hours that begin at `from` and end at `to`.
/// Hours that end before they begin run past midnight; equal times are no
/// hours at all.
pub fn in_quiet_hours(from: NaiveTime, to: NaiveTime, now: NaiveTime) -> bool {
    if from == to {
        false
    } else if from < to {
        from <= now && now < to
    } else {
        now >= from || now < to
    }
}

/// "HH:MM" (24-hour) as a time.
pub fn parse_hhmm(text: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(text.trim(), "%H:%M").ok()
}

/// Where the shell leaves the desktop ids of the apps that posted a
/// notification this session: `$XDG_RUNTIME_DIR/pikko/notify-apps.json`, a
/// JSON array of ids. `None` without a runtime folder.
pub fn seen_file() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty())?;
    Some(PathBuf::from(dir).join("pikko").join("notify-apps.json"))
}

/// The ids in a seen-apps file's text: plain ones only, at most
/// [`MAX_APPS`]; nothing when the text is too big or not an array of text.
pub fn parse_seen(text: &str) -> Vec<String> {
    if text.len() > MAX_JSON_BYTES {
        return Vec::new();
    }
    let ids: Vec<String> = serde_json::from_str(text).unwrap_or_default();
    ids.into_iter()
        .filter(|id| is_plain_id(id))
        .take(MAX_APPS)
        .collect()
}
