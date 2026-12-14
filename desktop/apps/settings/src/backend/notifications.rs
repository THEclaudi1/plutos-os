//! Settings' Notifications & Focus page: the per-app rules. Quiet hours and
//! the alert sound are plain `PrefsSet` calls; the shell follows them (and
//! `rules-json`) itself.
//!
//! Rules this module keeps:
//! - Rules are one JSON text in `rules-json`, at most 64 KB and 200 apps
//!   ([`pikko_syscore::notify_rules`]); a text that can't be trusted counts as
//!   "no rules" and is replaced only when the person changes a rule.
//! - A rule can be set only for an installed app (an id from the system's
//!   application list); the page names an app by that id, never by a path.
//! - There is no lock-screen switch, global or per app.
//! - The list is the installed apps that posted a notification this session
//!   (the shell leaves their ids in a small file), the pinned apps, and the
//!   apps that already have a rule (so a rule can always be undone). Names
//!   are cleaned.

use std::io::Read;
use std::rc::Rc;

use gio::prelude::*;
use pikko_app_bridge::{NotifyAppView, NotifyRule, NotifyRulesReply};
use pikko_syscore::notify_rules::{self, MAX_JSON_BYTES, Rule, Rules};
use serde_json::Value;

use super::ai::InstalledApps;

const NOT_AN_APP: &str = "That isn't an app on this computer.";
const NOT_SAVED: &str = "I couldn't save that notification rule.";
const LIST_FAILED: &str = "I couldn't make the list of apps.";

const SCHEMA: &str = "org.pikkoos.notifications";
const KEY: &str = "rules-json";

/// Where `rules-json` is kept.
pub trait RulesStore {
    /// The stored text, or `None` when the setting is not there.
    fn get(&self) -> Option<String>;
    fn set(&self, json: &str) -> Result<(), String>;
}

/// `org.pikkoos.notifications` `rules-json`, when the installed schema has it.
pub struct GRulesStore;

impl GRulesStore {
    fn settings() -> Option<gio::Settings> {
        let source = gio::SettingsSchemaSource::default()?;
        let schema = source.lookup(SCHEMA, true)?;
        schema.has_key(KEY).then(|| gio::Settings::new(SCHEMA))
    }
}

impl RulesStore for GRulesStore {
    fn get(&self) -> Option<String> {
        Some(Self::settings()?.string(KEY).to_string())
    }

    fn set(&self, json: &str) -> Result<(), String> {
        let settings = Self::settings().ok_or_else(|| NOT_SAVED.to_owned())?;
        settings
            .set_string(KEY, json)
            .map_err(|_| NOT_SAVED.to_owned())?;
        Ok(())
    }
}

/// Apps that have posted this session or are pinned, as desktop ids without
/// `.desktop`.
pub type KnownApps = Rc<dyn Fn() -> Vec<String>>;

/// The shell's seen-apps file plus `org.pikkoos.shell` `pinned-apps`.
pub fn known_apps() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(file) = notify_rules::seen_file()
        && let Ok(f) = std::fs::File::open(file)
    {
        let mut text = String::new();
        if f.take(MAX_JSON_BYTES as u64 + 1)
            .read_to_string(&mut text)
            .is_ok()
        {
            out.extend(notify_rules::parse_seen(&text));
        }
    }
    if let Some(source) = gio::SettingsSchemaSource::default()
        && let Some(schema) = source.lookup("org.pikkoos.shell", true)
        && schema.has_key("pinned-apps")
    {
        let pinned = gio::Settings::new("org.pikkoos.shell").strv("pinned-apps");
        out.extend(
            pinned
                .iter()
                .map(|id| notify_rules::bare_id(id.as_str()).to_owned())
                .filter(|id| notify_rules::is_plain_id(id)),
        );
    }
    out
}

pub struct Notifications {
    store: Rc<dyn RulesStore>,
    installed: InstalledApps,
    known: KnownApps,
}

impl Notifications {
    pub fn new(store: Rc<dyn RulesStore>, installed: InstalledApps, known: KnownApps) -> Self {
        Notifications {
            store,
            installed,
            known,
        }
    }

    pub fn production() -> Self {
        Notifications::new(
            Rc::new(GRulesStore),
            Rc::new(super::ai::installed_apps),
            Rc::new(known_apps),
        )
    }

    /// The rules now stored (the defaults when the text can't be trusted).
    fn rules(&self) -> Rules {
        self.store
            .get()
            .map_or_else(Rules::default, |text| Rules::parse(&text))
    }

    fn reply(&self, rules: &Rules) -> Result<Value, String> {
        let known = (self.known)();
        let apps: Vec<NotifyAppView> = (self.installed)()
            .into_iter()
            .filter(|(id, _)| {
                known.iter().any(|k| k == id)
                    || rules.rule_for(Some(id.as_str())) != Rule::default()
            })
            .map(|(id, name)| {
                let rule = rules.rule_for(Some(id.as_str()));
                NotifyAppView {
                    desktop_id: id,
                    name,
                    rule: NotifyRule {
                        banners: rule.banners,
                        sound: rule.sound,
                    },
                }
            })
            .collect();
        serde_json::to_value(NotifyRulesReply { apps }).map_err(|_| LIST_FAILED.to_owned())
    }

    /// `NotifyRulesList`.
    pub fn list(&self) -> Result<Value, String> {
        self.reply(&self.rules())
    }

    /// `NotifyRuleSet`: only an installed app's id is accepted.
    pub fn set(&self, desktop_id: &str, rule: NotifyRule) -> Result<Value, String> {
        let id = notify_rules::bare_id(desktop_id);
        if !(self.installed)().iter().any(|(i, _)| i == id) {
            return Err(NOT_AN_APP.into());
        }
        let mut rules = self.rules();
        rules
            .set(
                id,
                Rule {
                    banners: rule.banners,
                    sound: rule.sound,
                },
            )
            .map_err(str::to_owned)?;
        let json = rules.to_json();
        if json.len() > MAX_JSON_BYTES {
            return Err(NOT_SAVED.into());
        }
        self.store.set(&json)?;
        self.reply(&rules)
    }
}
