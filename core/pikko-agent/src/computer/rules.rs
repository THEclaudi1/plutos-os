//! Which on-screen actions are fine, which need a yes, and which stop for the user.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use regex::Regex;
use serde::Deserialize;

use super::action::{ComputerAction, Element, Point, Rect, Target};

/// Keys the assistant may press.
pub const ALLOWED_KEYS: &[&str] = &[
    "enter",
    "tab",
    "shift+tab",
    "escape",
    "up",
    "down",
    "left",
    "right",
    "space",
    "backspace",
    "delete",
    "cmd+c",
    "cmd+v",
    "cmd+a",
    "cmd+f",
    "cmd+t",
    "cmd+w",
    "cmd+z",
    "home",
    "end",
    "pageup",
    "pagedown",
];

const RISKY_WORDS: &str = "send|post|publish|buy|pay|order|delete|remove|erase|format|uninstall|confirm|submit|accept|agree|transfer";
const SECRET_NAMES: &str =
    r"password|passcode|\bpin\b|card number|cvv|cvc|one-time code|verification code";
const SIGN_IN_TITLES: &str = r"sign in|log in|two-factor|2fa|captcha|verify you are human";
/// Mac windows that ask for a password or Touch ID, matched inside the owner id.
const AUTH_WINDOW_OWNERS: &[&str] = &["securityagent", "coreautha", "usernotificationcenter"];
/// Pikko's own prompts: always the user's, whatever the window is called.
const PIKKO_PROMPT_OWNERS: &[&str] = &["org.pikkoos.shell.prompt", "org.pikkoos.polkit"];

/// What a refusal says when the model aims at one of Pikko's own surfaces.
/// The input helper refuses with the same words (`PIKKO_OWN` there).
pub const PIKKO_OWN_WORDS: &str = "That belongs to Plutos, so I didn't touch it.";
/// Pikko's own surfaces: approval cards, banners and the computer-control bar.
const PIKKO_SURFACE_OWNERS: &[&str] = &[
    "org.pikkoos.shell",
    "org.pikkoos.shell.banner",
    "org.pikkoos.shell.bar",
];

/// Whole words in an app id that name a program which runs what is typed
/// into it: Pikko Terminal (`org.pikkoos.Terminal`), gnome-terminal, console,
/// ptyxis, kitty, foot, alacritty, konsole, xterm, wezterm, tilix, terminator.
const COMMAND_APP_WORDS: &[&str] = &[
    "terminal",
    "console",
    "ptyxis",
    "kitty",
    "foot",
    "footclient",
    "alacritty",
    "konsole",
    "xterm",
    "uxterm",
    "wezterm",
    "tilix",
    "terminator",
    "rxvt",
    "urxvt",
    "st",
    "krunner",
    "rofi",
    "wofi",
    "dmenu",
    "ulauncher",
    "fuzzel",
];
/// Window titles of "Run a command" boxes.
const RUN_DIALOG_TITLE: &str = r"run (?:a )?(?:command|program|application)|^run$|enter a command";

/// True when `e` is in an app that executes what is typed into it, or in a Run dialog.
fn runs_commands(e: &Element) -> bool {
    let id = e.app_bundle.to_lowercase();
    let id = id.strip_suffix(".desktop").unwrap_or(&id);
    id.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| COMMAND_APP_WORDS.contains(&w))
        || RULES.run_dialog.is_match(&e.window_title)
}

fn is_pikko_surface(e: &Element) -> bool {
    PIKKO_SURFACE_OWNERS
        .iter()
        .any(|o| e.app_bundle.eq_ignore_ascii_case(o))
}

/// True when `owner` is a system window that asks the user to prove who they are.
pub fn is_system_prompt_owner(owner: &str) -> bool {
    let o = owner.to_lowercase();
    AUTH_WINDOW_OWNERS.iter().any(|w| o.contains(w)) || PIKKO_PROMPT_OWNERS.iter().any(|w| o == *w)
}

static REGEX_BUILDS: AtomicUsize = AtomicUsize::new(0);

/// The fixed patterns, built once on first use.
struct RuleRegexes {
    risky: Regex,
    secret: Regex,
    sign_in: Regex,
    run_dialog: Regex,
}

static RULES: LazyLock<RuleRegexes> = LazyLock::new(|| {
    REGEX_BUILDS.fetch_add(1, Ordering::SeqCst);
    RuleRegexes {
        risky: word_regex(RISKY_WORDS),
        secret: Regex::new(&format!("(?i){SECRET_NAMES}")).expect("fixed pattern"),
        sign_in: word_regex(SIGN_IN_TITLES),
        run_dialog: Regex::new(&format!("(?i){RUN_DIALOG_TITLE}")).expect("fixed pattern"),
    }
});

/// How many times the rule patterns were built (1 once any rule has run).
pub fn rule_regex_builds() -> usize {
    REGEX_BUILDS.load(Ordering::SeqCst)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Allow,
    AskFirst { preview: String },
    HandOver { reason: String },
    Reject { reason: String },
}

/// Apps and windows the assistant never sees and never targets.
#[derive(Debug, Clone, PartialEq)]
pub struct NeverShow {
    pub bundle_ids: Vec<String>,
    /// Display names of the same apps, so opening them by name is refused too.
    pub app_names: Vec<String>,
    /// A window whose title contains any of these (any capitals) is hidden.
    pub title_words: Vec<String>,
}

impl Default for NeverShow {
    fn default() -> Self {
        Self {
            bundle_ids: [
                "com.1password.1password",
                "com.bitwarden.desktop",
                "org.keepassxc.KeePassXC",
                "com.apple.keychainaccess",
                "com.apple.Passwords",
                "org.gnome.seahorse.Application",
                "org.gnome.World.Secrets",
                "org.pikkoos.shell.bar",
            ]
            .map(String::from)
            .to_vec(),
            app_names: [
                "1Password",
                "Bitwarden",
                "KeePassXC",
                "Keychain Access",
                "Passwords",
                "Passwords and Keys",
                "Secrets",
            ]
            .map(String::from)
            .to_vec(),
            title_words: vec!["Private".into(), "Incognito".into()],
        }
    }
}

impl NeverShow {
    /// Reads the editable file (`~/.config/pikko/never-show.toml`). Entries are added
    /// to the built-in list, which always stays.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Raw {
            bundle_ids: Vec<String>,
            app_names: Vec<String>,
            title_words: Vec<String>,
        }
        fn merge(base: &mut Vec<String>, extra: Vec<String>) {
            for x in extra {
                if !base.iter().any(|b| b.eq_ignore_ascii_case(&x)) {
                    base.push(x);
                }
            }
        }
        let raw: Raw = toml::from_str(text)
            .map_err(|_| "The never-show list isn't written correctly.".to_string())?;
        let mut me = Self::default();
        merge(&mut me.bundle_ids, raw.bundle_ids);
        merge(&mut me.app_names, raw.app_names);
        merge(&mut me.title_words, raw.title_words);
        Ok(me)
    }

    pub fn hides_app_name(&self, name: &str) -> bool {
        let n = name.trim().trim_end_matches(".app").trim();
        let lower = n.to_lowercase();
        // A name, or a name then a space and more ("1Password 7").
        let by_name = self.app_names.iter().any(|a| {
            let a = a.to_lowercase();
            lower == a
                || lower
                    .strip_prefix(&a)
                    .is_some_and(|rest| rest.starts_with(' '))
        });
        // A desktop id ("org.keepassxc.KeePassXC.desktop") or a bundle id.
        let id = lower.strip_suffix(".desktop").unwrap_or(&lower);
        by_name || self.bundle_ids.iter().any(|b| b.eq_ignore_ascii_case(id))
    }

    pub fn hides(&self, e: &Element) -> bool {
        let title = e.window_title.to_lowercase();
        self.bundle_ids
            .iter()
            .any(|b| b.eq_ignore_ascii_case(&e.app_bundle))
            || self
                .title_words
                .iter()
                .any(|w| !w.is_empty() && title.contains(&w.to_lowercase()))
    }
}

fn word_regex(words: &str) -> Regex {
    Regex::new(&format!(r"(?i)\b(?:{words})\b")).expect("fixed pattern")
}

fn hard_stop(e: &Element) -> Option<String> {
    let owner = e.app_bundle.to_lowercase();
    let title = e.window_title.to_lowercase();
    // The prompt is asked first: the shell lists it as a must-hide (secure)
    // element too, and "prove it's you" is the better words for it.
    let why = if PIKKO_PROMPT_OWNERS.iter().any(|o| owner == *o)
        || (is_system_prompt_owner(&owner) && title.contains("authenticat"))
    {
        "Your computer is asking you to prove it's you."
    } else if e.role == "AXSecureTextField" || e.secure {
        "This is a password box."
    } else if RULES.secret.is_match(&e.name) {
        "This asks for a secret code or card detail."
    } else if RULES.sign_in.is_match(&e.window_title) {
        "This page is asking you to sign in or prove you're human."
    } else {
        return None;
    };
    Some(format!("This needs you: {why}"))
}

fn on_screen(p: Point, screens: &[Rect]) -> bool {
    screens.iter().any(|s| s.contains(p))
}

fn reject(reason: &str) -> Verdict {
    Verdict::Reject {
        reason: reason.into(),
    }
}

pub fn judge(
    action: &ComputerAction,
    target: Option<&Element>,
    focused: Option<&Element>,
    screens: &[Rect],
    never_show: &NeverShow,
) -> Verdict {
    // Points off every screen are refused, never moved onto one.
    let points: Vec<Point> = match action {
        ComputerAction::Click {
            target: Target::Point(p),
            ..
        } => vec![*p],
        ComputerAction::Drag { from, to } => vec![*from, *to],
        _ => vec![],
    };
    if points.iter().any(|p| !on_screen(*p, screens)) {
        return reject("That spot isn't on any screen.");
    }

    match action {
        ComputerAction::Press { combo }
            if !ALLOWED_KEYS.contains(&combo.trim().to_lowercase().as_str()) =>
        {
            return reject("I can't press that key.");
        }
        ComputerAction::Click {
            target: Target::Element(_),
            ..
        } if target.is_none() => {
            return reject("I can't find that on screen.");
        }
        ComputerAction::Click {
            target: Target::Element(_),
            ..
        } if target.is_some_and(|t| !t.enabled) => {
            return reject("That isn't available to click right now.");
        }
        ComputerAction::OpenApp { name } if never_show.hides_app_name(name) => {
            return reject("I'm not allowed to use that app or window.");
        }
        _ => {}
    }

    let acts = matches!(
        action,
        ComputerAction::Click { .. }
            | ComputerAction::Drag { .. }
            | ComputerAction::Scroll { .. }
            | ComputerAction::Type { .. }
            | ComputerAction::Press { .. }
    );
    if !acts {
        return Verdict::Allow;
    }
    let types = matches!(
        action,
        ComputerAction::Type { .. } | ComputerAction::Press { .. }
    );
    let involved: Vec<&Element> = target
        .into_iter()
        .chain(types.then_some(focused).flatten())
        .collect();

    // Pikko's own cards, banners and bar are never clicked or typed into: the
    // person is told, because a model reaching for them is not behaving.
    if involved.iter().any(|e| is_pikko_surface(e)) {
        return Verdict::HandOver {
            reason: PIKKO_OWN_WORDS.into(),
        };
    }
    if involved.iter().any(|e| never_show.hides(e)) {
        return reject("I'm not allowed to use that app or window.");
    }
    if let Some(reason) = involved.iter().find_map(|e| hard_stop(e)) {
        return Verdict::HandOver { reason };
    }
    // Typing or pressing a key into a terminal or Run box is running a
    // command. Every such step waits for the person's yes.
    if types && let Some(e) = involved.iter().find(|e| runs_commands(e)) {
        let what = match action {
            ComputerAction::Type { .. } => "Type into".to_string(),
            ComputerAction::Press { combo } => format!("Press {}", combo.trim().to_lowercase()),
            _ => String::new(),
        };
        let place = if e.window_title.is_empty() {
            e.app_bundle.as_str()
        } else {
            e.window_title.as_str()
        };
        return Verdict::AskFirst {
            preview: format!(
                "{what} a place that runs commands (\"{place}\"). Anything typed there can run."
            ),
        };
    }
    if matches!(
        action,
        ComputerAction::Click { .. } | ComputerAction::Drag { .. }
    ) && let Some(e) = target
        && RULES.risky.is_match(&e.name)
    {
        return Verdict::AskFirst {
            preview: format!("Click \"{}\"", e.name),
        };
    }
    // Enter or space on a focused button is the same as clicking it.
    if let ComputerAction::Press { combo } = action
        && let combo = combo.trim().to_lowercase()
        && (combo == "enter" || combo == "space")
        && let Some(f) = focused
        && (RULES.risky.is_match(&f.name)
            || (combo == "enter" && RULES.risky.is_match(&f.window_title)))
    {
        return Verdict::AskFirst {
            preview: format!("Press {combo} on \"{}\"", f.name),
        };
    }
    if let ComputerAction::Click {
        target: Target::Point(p),
        ..
    } = action
        && target.is_none()
    {
        return Verdict::AskFirst {
            preview: format!(
                "I can't tell what is under the pointer at ({:.0}, {:.0}).",
                p.x, p.y
            ),
        };
    }
    Verdict::Allow
}
