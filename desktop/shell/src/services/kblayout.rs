//! The keyboard layouts for the menu bar's indicator and picker.
//!
//! The person's layouts are GNOME's input sources (`org.gnome.desktop.input-sources
//! sources`, the `xkb` ones, in order), the same list Settings edits and
//! `pikko-session` hands to labwc as `XKB_DEFAULT_LAYOUT`, with Alt+Shift
//! (`grp:alt_shift_toggle`) switching between them inside the compositor.
//!
//! labwc has no way to ask it which layout is active, so the shell learns it
//! the way every Wayland client does: GDK's keyboard reports the group the
//! compositor sends with the modifiers. That reaches the shell whenever one of
//! its own surfaces has the keyboard (a click on the menu bar gives it), so the
//! indicator is exact when the person looks at it and may lag a switch made in
//! another app's window until then.
//!
//! Picking a layout from the menu bar has no compositor call to ride on
//! either: the shell records which layout should come first
//! (`pikko_session::compose::set_layout_first`), composes the labwc folder again
//! and runs `labwc --reconfigure`, as Settings does for a change of layouts.
//! The compositor then starts in the picked layout and Alt+Shift goes on
//! through the rest. A reconfigure also clears a latched sticky key.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gtk4::gdk;
use gtk4::gio;
use gtk4::prelude::*;
use pikko_bridge::KeyboardLayoutView;

pub const SCHEMA: &str = "org.gnome.desktop.input-sources";
const KEY: &str = "sources";

pub const NOT_SWITCHED: &str = "Plutos couldn't switch the keyboard layout. Try again.";
const GONE: &str = "That keyboard layout isn't in your list any more.";

/// The short name a layout shows in the menu bar ("EN", "TA", "AR") from its
/// xkb id (`us`, `in+tam`, `ara`): the language it types, which is what
/// Windows and GNOME show too. An id with no known language shows its
/// layout code, capitals, at most three letters.
pub fn short_name(id: &str) -> String {
    let (layout, variant) = id.split_once('+').unwrap_or((id, ""));
    // Indian layouts are told apart by their variant (`in` alone is Hindi).
    if layout == "in" {
        let code = [
            ("tam", "TA"),
            ("mal", "ML"),
            ("tel", "TE"),
            ("kan", "KN"),
            ("ben", "BN"),
            ("guj", "GU"),
            ("guru", "PA"),
            ("ori", "OR"),
            ("urd", "UR"),
            ("eng", "EN"),
        ]
        .iter()
        .find(|(prefix, _)| variant.starts_with(prefix))
        .map_or("HI", |(_, code)| *code);
        return code.to_string();
    }
    let code = match layout {
        "us" | "gb" | "au" | "nz" | "ie" | "za" => "EN",
        "ara" | "iq" | "sy" | "eg" | "ma" | "dz" | "tn" | "sa" => "AR",
        "de" | "at" | "ch" => "DE",
        "fr" | "be" => "FR",
        "es" | "latam" => "ES",
        "it" => "IT",
        "pt" | "br" => "PT",
        "ru" => "RU",
        "ua" => "UK",
        "jp" => "JA",
        "kr" => "KO",
        "cn" | "tw" => "ZH",
        "ir" => "FA",
        "il" => "HE",
        "gr" => "EL",
        "tr" => "TR",
        "pl" => "PL",
        "nl" => "NL",
        "se" => "SV",
        "no" => "NO",
        "dk" => "DA",
        "fi" => "FI",
        "cz" => "CS",
        "hu" => "HU",
        "th" => "TH",
        "vn" => "VI",
        "lk" => "SI",
        "np" => "NE",
        "pk" => "UR",
        "bd" => "BN",
        _ => "",
    };
    if code.is_empty() {
        layout.chars().take(3).collect::<String>().to_uppercase()
    } else {
        code.to_string()
    }
}

/// The language a short name stands for, in English, for the picker's list.
fn language_name(code: &str) -> Option<&'static str> {
    Some(match code {
        "EN" => "English",
        "TA" => "Tamil",
        "HI" => "Hindi",
        "ML" => "Malayalam",
        "TE" => "Telugu",
        "KN" => "Kannada",
        "BN" => "Bengali",
        "GU" => "Gujarati",
        "PA" => "Punjabi",
        "OR" => "Odia",
        "UR" => "Urdu",
        "AR" => "Arabic",
        "DE" => "German",
        "FR" => "French",
        "ES" => "Spanish",
        "IT" => "Italian",
        "PT" => "Portuguese",
        "RU" => "Russian",
        "UK" => "Ukrainian",
        "JA" => "Japanese",
        "KO" => "Korean",
        "ZH" => "Chinese",
        "FA" => "Persian",
        "HE" => "Hebrew",
        "EL" => "Greek",
        "TR" => "Turkish",
        "PL" => "Polish",
        "NL" => "Dutch",
        "SV" => "Swedish",
        "NO" => "Norwegian",
        "DA" => "Danish",
        "FI" => "Finnish",
        "CS" => "Czech",
        "HU" => "Hungarian",
        "TH" => "Thai",
        "VI" => "Vietnamese",
        "SI" => "Sinhala",
        "NE" => "Nepali",
        _ => return None,
    })
}

/// A layout name made only of letters, digits, `_` and `-` (what labwc is
/// given; one that isn't makes `pikko-session` skip the whole list).
fn is_xkb_name(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The `xkb` ids among GNOME's input sources, in order; empty when any of
/// them is not a plain layout name (the compositor then has its default).
pub fn xkb_ids(sources: &[(String, String)]) -> Vec<String> {
    let ids: Vec<String> = sources
        .iter()
        .filter(|(kind, _)| kind == "xkb")
        .map(|(_, id)| id.clone())
        .collect();
    let plain = ids.iter().all(|id| {
        let (l, v) = id.split_once('+').unwrap_or((id, ""));
        is_xkb_name(l) && (v.is_empty() || is_xkb_name(v))
    });
    if plain { ids } else { Vec::new() }
}

/// The picker's names for `ids`: the language, with the layout id after it
/// when two layouts type the same language.
pub fn labels(ids: &[String]) -> Vec<String> {
    let names: Vec<String> = ids.iter().map(|id| short_name(id)).collect();
    ids.iter()
        .zip(&names)
        .map(|(id, code)| {
            let base = language_name(code).unwrap_or(code.as_str()).to_string();
            if names.iter().filter(|n| *n == code).count() > 1 {
                format!("{base} ({id})")
            } else {
                base
            }
        })
        .collect()
}

/// The layout (by its place in the person's list) the compositor is typing
/// in, from its group `group` (its place in the list the compositor was
/// given, which starts at layout number `first`). `None` when `n` is 0.
pub fn current_layout(group: i32, first: usize, n: usize) -> Option<usize> {
    if n == 0 {
        return None;
    }
    let group = usize::try_from(group).ok().filter(|g| *g < n).unwrap_or(0);
    Some((group + first) % n)
}

pub struct Layouts {
    settings: gio::Settings,
    runtime: Option<PathBuf>,
    ids: RefCell<Vec<String>>,
    /// Which layout the compositor was last told to start in.
    first: Cell<usize>,
    /// The layout typing now, in the person's order.
    current: Cell<usize>,
    /// Told whenever the view changes.
    changed: Box<dyn Fn(KeyboardLayoutView)>,
    /// A switch is under way: a second click waits.
    busy: Cell<bool>,
}

thread_local! {
    static LAYOUTS: RefCell<Option<Rc<Layouts>>> = const { RefCell::new(None) };
}

/// Starts following the layouts; `changed` gets the view now and after every
/// change. Does nothing without GNOME's input-sources schema (a missing key
/// would abort the process, so look first).
pub fn start(changed: impl Fn(KeyboardLayoutView) + 'static) {
    let Some(source) = gio::SettingsSchemaSource::default() else {
        return;
    };
    let Some(schema) = source.lookup(SCHEMA, true) else {
        return;
    };
    if !schema.has_key(KEY) {
        return;
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    let me = Rc::new(Layouts {
        settings: gio::Settings::new(SCHEMA),
        runtime,
        ids: RefCell::new(Vec::new()),
        first: Cell::new(0),
        current: Cell::new(0),
        changed: Box::new(changed),
        busy: Cell::new(false),
    });
    me.reload();
    let list = me.clone();
    me.settings
        .connect_changed(Some(KEY), move |_, _| list.reload());
    // The group the compositor reports with the keyboard's modifiers.
    if let Some(keyboard) = gdk::Display::default()
        .and_then(|d| d.default_seat())
        .and_then(|s| s.keyboard())
    {
        let seen = me.clone();
        keyboard
            .connect_active_layout_index_notify(move |k| seen.group_is(k.active_layout_index()));
    }
    LAYOUTS.with(|l| *l.borrow_mut() = Some(me));
}

/// The indicator's state now (`None` before [`start`] or without the schema).
pub fn view() -> Option<KeyboardLayoutView> {
    LAYOUTS.with(|l| l.borrow().as_ref().map(|me| me.view()))
}

/// Switches to layout `index` of the person's list.
pub async fn pick(index: usize) -> Result<(), String> {
    let me = LAYOUTS
        .with(|l| l.borrow().clone())
        .ok_or_else(|| NOT_SWITCHED.to_string())?;
    me.pick(index).await
}

impl Layouts {
    fn view(&self) -> KeyboardLayoutView {
        let ids = self.ids.borrow();
        KeyboardLayoutView {
            names: ids.iter().map(|id| short_name(id)).collect(),
            labels: labels(&ids),
            current: self.current.get() as u32,
        }
    }

    fn tell(&self) {
        (self.changed)(self.view());
    }

    /// The list changed (Settings edited it, or this is the start): read it
    /// again, and the layout the compositor starts in, which Settings reset.
    fn reload(&self) {
        let sources: Vec<(String, String)> = self
            .settings
            .value(KEY)
            .get::<Vec<(String, String)>>()
            .unwrap_or_default();
        let ids = xkb_ids(&sources);
        let first = self
            .runtime
            .as_deref()
            .map(pikko_session::compose::layout_first)
            .unwrap_or(0);
        let first = if first < ids.len() { first } else { 0 };
        self.first.set(first);
        self.current.set(first);
        *self.ids.borrow_mut() = ids;
        self.tell();
    }

    /// The compositor's group, as GDK reports it.
    fn group_is(&self, group: i32) {
        let n = self.ids.borrow().len();
        let Some(now) = current_layout(group, self.first.get(), n) else {
            return;
        };
        if self.current.replace(now) != now {
            self.tell();
        }
    }

    async fn pick(&self, index: usize) -> Result<(), String> {
        let n = self.ids.borrow().len();
        if index >= n {
            return Err(GONE.to_string());
        }
        if index == self.current.get() {
            return Ok(());
        }
        let Some(runtime) = self.runtime.clone() else {
            return Err(NOT_SWITCHED.to_string());
        };
        if self.busy.replace(true) {
            return Err(NOT_SWITCHED.to_string());
        }
        let before = self.first.get();
        // Set first, so a notice from GDK during the reconfigure is read
        // against the new start.
        self.first.set(index);
        let done = gio::spawn_blocking(move || apply(&runtime, index)).await;
        self.busy.set(false);
        if matches!(done, Ok(true)) {
            self.current.set(index);
            self.tell();
            Ok(())
        } else {
            self.first.set(before);
            if let Some(runtime) = &self.runtime {
                let _ = pikko_session::compose::set_layout_first(runtime, before);
            }
            eprintln!("pikko-shell: switching the keyboard layout failed");
            Err(NOT_SWITCHED.to_string())
        }
    }
}

/// Records the start layout, composes the labwc folder and reconfigures
/// labwc (blocking).
fn apply(runtime: &std::path::Path, first: usize) -> bool {
    use pikko_session::compose::{
        compose_user_config, reconfigure_labwc, set_layout_first, user_config_dir,
    };
    let Some(user) = user_config_dir() else {
        return false;
    };
    set_layout_first(runtime, first).is_ok()
        && compose_user_config(
            std::path::Path::new(pikko_session::env::LABWC_CONFIG_DIR),
            &user,
            runtime,
        )
        .is_ok()
        && reconfigure_labwc()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(short_name("us"), "EN");
        assert_eq!(short_name("in+tam"), "TA");
        assert_eq!(short_name("in"), "HI");
        assert_eq!(short_name("in+eng"), "EN");
        assert_eq!(short_name("ara"), "AR");
        assert_eq!(short_name("ro"), "RO");
        assert_eq!(short_name("xyzw"), "XYZ");
    }

    #[test]
    fn xkb_only_and_plain() {
        let s = |k: &str, i: &str| (k.to_string(), i.to_string());
        assert_eq!(
            xkb_ids(&[
                s("xkb", "us"),
                s("ibus", "m17n:ta:tamil99"),
                s("xkb", "in+tam")
            ]),
            vec!["us", "in+tam"]
        );
        assert!(xkb_ids(&[s("xkb", "us"), s("xkb", "a b")]).is_empty());
    }

    #[test]
    fn same_language_gets_the_id() {
        let ids = vec!["us".to_string(), "gb".to_string(), "in+tam".to_string()];
        assert_eq!(labels(&ids), vec!["English (us)", "English (gb)", "Tamil"]);
    }

    #[test]
    fn the_group_follows_the_start() {
        assert_eq!(current_layout(0, 0, 3), Some(0));
        assert_eq!(current_layout(1, 2, 3), Some(0));
        assert_eq!(current_layout(0, 2, 3), Some(2));
        assert_eq!(current_layout(5, 0, 3), Some(0));
        assert_eq!(current_layout(0, 0, 0), None);
    }
}
