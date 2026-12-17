//! Editable keyboard shortcuts: the closed list of ids, their defaults and
//! actions, display-to-labwc key conversion, and the user's overrides.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ShortcutId {
    CommandBar,
    ControlCentre,
    Notifications,
    Overview,
    Lock,
    FocusMenuBar,
    FocusDock,
    OpenHome,
    SnapLeft,
    SnapRight,
    Maximise,
    MoveScreenLeft,
    MoveScreenRight,
    Minimise,
    SwitchWindows,
    CloseWindow,
    OpenTerminal,
    MagnifierIn,
    MagnifierOut,
    Screenshot,
    ScreenshotBar,
    OpenSettings,
    ForceQuit,
}

/// What a shortcut does: run one `pikko-shellctl` verb, or a labwc action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutAction {
    Shellctl(&'static str),
    Labwc(&'static str, Option<(&'static str, &'static str)>),
}

impl ShortcutId {
    pub const ALL: [ShortcutId; 23] = [
        ShortcutId::CommandBar,
        ShortcutId::ControlCentre,
        ShortcutId::Notifications,
        ShortcutId::Overview,
        ShortcutId::Lock,
        ShortcutId::FocusMenuBar,
        ShortcutId::FocusDock,
        ShortcutId::OpenHome,
        ShortcutId::SnapLeft,
        ShortcutId::SnapRight,
        ShortcutId::Maximise,
        ShortcutId::MoveScreenLeft,
        ShortcutId::MoveScreenRight,
        ShortcutId::Minimise,
        ShortcutId::SwitchWindows,
        ShortcutId::CloseWindow,
        ShortcutId::OpenTerminal,
        ShortcutId::MagnifierIn,
        ShortcutId::MagnifierOut,
        ShortcutId::Screenshot,
        ShortcutId::ScreenshotBar,
        ShortcutId::OpenSettings,
        ShortcutId::ForceQuit,
    ];

    /// Ids whose verb and `rc.xml` keybind exist today (ruling 23). Task 30
    /// added `Overview` (`toggle-overview`, Super+Tab); Task 32 added
    /// `ScreenshotBar` (`screenshot-bar`, Shift+Print), so every id is live.
    pub fn live() -> &'static [ShortcutId] {
        const LIVE: [ShortcutId; 23] = [
            ShortcutId::CommandBar,
            ShortcutId::ControlCentre,
            ShortcutId::Notifications,
            ShortcutId::Overview,
            ShortcutId::Lock,
            ShortcutId::FocusMenuBar,
            ShortcutId::FocusDock,
            ShortcutId::OpenHome,
            ShortcutId::SnapLeft,
            ShortcutId::SnapRight,
            ShortcutId::Maximise,
            ShortcutId::MoveScreenLeft,
            ShortcutId::MoveScreenRight,
            ShortcutId::Minimise,
            ShortcutId::SwitchWindows,
            ShortcutId::CloseWindow,
            ShortcutId::OpenTerminal,
            ShortcutId::MagnifierIn,
            ShortcutId::MagnifierOut,
            ShortcutId::Screenshot,
            ShortcutId::ScreenshotBar,
            ShortcutId::OpenSettings,
            ShortcutId::ForceQuit,
        ];
        &LIVE
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::CommandBar => "Open the command bar",
            Self::ControlCentre => "Open the control centre",
            Self::Notifications => "Open notifications",
            Self::Overview => "Show all windows and spaces",
            Self::Lock => "Lock the screen",
            Self::FocusMenuBar => "Go to the menu bar",
            Self::FocusDock => "Go to the dock",
            Self::OpenHome => "Open your home folder",
            Self::SnapLeft => "Snap window to the left",
            Self::SnapRight => "Snap window to the right",
            Self::Maximise => "Maximise or restore window",
            Self::MoveScreenLeft => "Move window to the screen on the left",
            Self::MoveScreenRight => "Move window to the screen on the right",
            Self::Minimise => "Minimise window",
            Self::SwitchWindows => "Switch windows",
            Self::CloseWindow => "Close window",
            Self::OpenTerminal => "Open a terminal",
            Self::MagnifierIn => "Zoom in",
            Self::MagnifierOut => "Zoom out",
            Self::Screenshot => "Take a screenshot",
            Self::ScreenshotBar => "Open the screenshot bar",
            Self::OpenSettings => "Open Settings",
            Self::ForceQuit => "Force quit an app",
        }
    }

    /// The default key in labwc syntax.
    pub fn default_key(self) -> &'static str {
        match self {
            Self::CommandBar => "W-space",
            Self::ControlCentre => "W-c",
            Self::Notifications => "W-n",
            Self::Overview => "W-Tab",
            Self::Lock => "W-l",
            Self::FocusMenuBar => "W-m",
            Self::FocusDock => "W-d",
            Self::OpenHome => "W-e",
            Self::SnapLeft => "W-Left",
            Self::SnapRight => "W-Right",
            Self::Maximise => "W-Up",
            Self::MoveScreenLeft => "W-S-Left",
            Self::MoveScreenRight => "W-S-Right",
            Self::Minimise => "W-h",
            Self::SwitchWindows => "A-Tab",
            Self::CloseWindow => "A-F4",
            Self::OpenTerminal => "C-A-t",
            Self::MagnifierIn => "W-plus",
            Self::MagnifierOut => "W-minus",
            Self::Screenshot => "Print",
            Self::ScreenshotBar => "S-Print",
            Self::OpenSettings => "C-comma",
            Self::ForceQuit => "C-A-Escape",
        }
    }

    pub fn action(self) -> ShortcutAction {
        use ShortcutAction::{Labwc, Shellctl};
        match self {
            Self::CommandBar => Shellctl("toggle-command-bar"),
            Self::ControlCentre => Shellctl("toggle-control-centre"),
            Self::Notifications => Shellctl("toggle-notifications"),
            Self::Overview => Shellctl("toggle-overview"),
            Self::Lock => Shellctl("lock"),
            Self::FocusMenuBar => Shellctl("focus-menu-bar"),
            Self::FocusDock => Shellctl("focus-dock"),
            Self::OpenHome => Shellctl("open-home"),
            Self::SnapLeft => Labwc("SnapToEdge", Some(("direction", "left"))),
            Self::SnapRight => Labwc("SnapToEdge", Some(("direction", "right"))),
            Self::Maximise => Labwc("ToggleMaximize", None),
            Self::MoveScreenLeft => Labwc("MoveToOutput", Some(("direction", "left"))),
            Self::MoveScreenRight => Labwc("MoveToOutput", Some(("direction", "right"))),
            Self::Minimise => Labwc("Iconify", None),
            Self::SwitchWindows => Labwc("NextWindow", None),
            Self::CloseWindow => Labwc("Close", None),
            Self::OpenTerminal => Shellctl("open-terminal"),
            Self::MagnifierIn => Labwc("ZoomIn", None),
            Self::MagnifierOut => Labwc("ZoomOut", None),
            Self::Screenshot => Shellctl("screenshot"),
            Self::ScreenshotBar => Shellctl("screenshot-bar"),
            Self::OpenSettings => Shellctl("open-settings"),
            Self::ForceQuit => Shellctl("force-quit"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyError {
    Empty,
    EmptyPart,
    UnknownModifier(String),
    UnknownKey(String),
    DuplicateModifier(String),
    ModifierOnly,
    /// A letter, digit or punctuation key needs Super, Ctrl or Alt with it,
    /// or the key could no longer be typed.
    NeedsModifier,
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "No key was given."),
            Self::EmptyPart => write!(f, "A key combination has an empty part."),
            Self::UnknownModifier(m) => write!(f, "\"{m}\" is not a key Plutos can combine with."),
            Self::UnknownKey(k) => write!(f, "\"{k}\" is not a key Plutos knows."),
            Self::DuplicateModifier(m) => write!(f, "\"{m}\" appears twice."),
            Self::ModifierOnly => write!(f, "Add a key after the modifiers."),
            Self::NeedsModifier => write!(f, "Hold Super, Ctrl or Alt with that key."),
        }
    }
}

impl std::error::Error for KeyError {}

/// Canonical labwc modifier order.
const MOD_ORDER: [char; 4] = ['W', 'C', 'A', 'S'];

fn modifier_letter(name: &str) -> Option<char> {
    match name.to_ascii_lowercase().as_str() {
        "super" | "win" | "windows" | "meta" => Some('W'),
        "ctrl" | "control" => Some('C'),
        "alt" => Some('A'),
        "shift" => Some('S'),
        _ => None,
    }
}

/// Named keys, lowercase display name to the xkb name labwc expects.
const NAMED: [(&str, &str); 26] = [
    ("space", "space"),
    ("tab", "Tab"),
    ("return", "Return"),
    ("enter", "Return"),
    ("escape", "Escape"),
    ("esc", "Escape"),
    ("backspace", "BackSpace"),
    ("delete", "Delete"),
    ("insert", "Insert"),
    ("home", "Home"),
    ("end", "End"),
    ("pageup", "Prior"),
    ("pagedown", "Next"),
    ("prior", "Prior"),
    ("next", "Next"),
    ("left", "Left"),
    ("right", "Right"),
    ("up", "Up"),
    ("down", "Down"),
    ("print", "Print"),
    ("plus", "plus"),
    ("minus", "minus"),
    ("equal", "equal"),
    ("comma", "comma"),
    ("period", "period"),
    ("slash", "slash"),
];

/// The xkb name for a key as typed (case-insensitive), and whether it may
/// stand alone or with Shift only (F keys and Print).
fn canon_key(name: &str) -> Option<(String, bool)> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return (c.is_ascii_alphanumeric()).then(|| (c.to_ascii_lowercase().to_string(), false));
    }
    let lower = name.to_ascii_lowercase();
    if let Some(n) = lower.strip_prefix('f').and_then(|d| d.parse::<u8>().ok())
        && (1..=24).contains(&n)
        && lower[1..].chars().all(|c| c.is_ascii_digit())
    {
        return Some((format!("F{n}"), true));
    }
    NAMED
        .iter()
        .find(|(k, _)| *k == lower)
        .map(|(_, v)| (v.to_string(), *v == "Print"))
}

fn build(mods: &[char], key: &str, free: bool) -> Result<String, KeyError> {
    if !free && !mods.iter().any(|m| matches!(m, 'W' | 'C' | 'A')) {
        return Err(KeyError::NeedsModifier);
    }
    let mut s = String::new();
    for m in MOD_ORDER {
        if mods.contains(&m) {
            s.push(m);
            s.push('-');
        }
    }
    s.push_str(key);
    Ok(s)
}

/// "Super+Space" -> `W-space`, "Ctrl+Alt+T" -> `C-A-t`. Modifiers come out in
/// labwc order (W, C, A, S) whatever order they were typed in.
pub fn to_labwc(display: &str) -> Result<String, KeyError> {
    if display.trim().is_empty() {
        return Err(KeyError::Empty);
    }
    let parts: Vec<&str> = display.split('+').map(str::trim).collect();
    if parts.iter().any(|p| p.is_empty()) {
        return Err(KeyError::EmptyPart);
    }
    let (key, mods) = parts.split_last().expect("non-empty");
    let mut letters = Vec::new();
    for m in mods {
        let l = modifier_letter(m).ok_or_else(|| KeyError::UnknownModifier((*m).to_string()))?;
        if letters.contains(&l) {
            return Err(KeyError::DuplicateModifier((*m).to_string()));
        }
        letters.push(l);
    }
    match canon_key(key) {
        Some((k, free)) => build(&letters, &k, free),
        None if modifier_letter(key).is_some() => Err(KeyError::ModifierOnly),
        None => Err(KeyError::UnknownKey((*key).to_string())),
    }
}

/// `W-S-Left` -> "Super+Shift+Left", `C-A-t` -> "Ctrl+Alt+T": the way the
/// Settings page shows a key. `to_labwc` reads the result back to the same key.
pub fn to_display(labwc_key: &str) -> String {
    let parts: Vec<&str> = labwc_key.split('-').collect();
    let Some((name, mods)) = parts.split_last() else {
        return String::new();
    };
    let mut out: Vec<String> = mods
        .iter()
        .map(|m| match *m {
            "W" => "Super".to_string(),
            "C" => "Ctrl".to_string(),
            "A" => "Alt".to_string(),
            "S" => "Shift".to_string(),
            other => other.to_string(),
        })
        .collect();
    out.push(match *name {
        "Prior" => "PageUp".to_string(),
        "Next" => "PageDown".to_string(),
        n => {
            let mut c = n.chars();
            match c.next() {
                Some(f) => f.to_ascii_uppercase().to_string() + c.as_str(),
                None => String::new(),
            }
        }
    });
    out.join("+")
}

/// Checks a key already in labwc syntax (`W-S-Left`). Only what `to_labwc`
/// can produce is accepted, so nothing odd reaches `rc.xml`.
pub fn validate_labwc_key(key: &str) -> Result<(), KeyError> {
    if key.is_empty() {
        return Err(KeyError::Empty);
    }
    let parts: Vec<&str> = key.split('-').collect();
    let (name, mods) = parts.split_last().expect("non-empty");
    let mut letters = Vec::new();
    for m in mods {
        let l = match *m {
            "W" => 'W',
            "C" => 'C',
            "A" => 'A',
            "S" => 'S',
            other => return Err(KeyError::UnknownModifier(other.to_string())),
        };
        if letters.contains(&l) {
            return Err(KeyError::DuplicateModifier(m.to_string()));
        }
        letters.push(l);
    }
    let (canon, free) = match canon_key(name) {
        Some(c) if c.0 == *name => c,
        _ => return Err(KeyError::UnknownKey(name.to_string())),
    };
    let rebuilt = build(&letters, &canon, free)?;
    if rebuilt == key {
        Ok(())
    } else {
        Err(KeyError::UnknownKey(key.to_string()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingsError {
    Json(String),
    Key(ShortcutId, KeyError),
}

impl fmt::Display for BindingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(e) => write!(f, "shortcuts file is not valid: {e}"),
            Self::Key(id, e) => write!(f, "{id:?}: {e}"),
        }
    }
}

impl std::error::Error for BindingsError {}

/// The user's key choices: only ids that differ from their default are kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bindings {
    overrides: BTreeMap<ShortcutId, String>,
}

impl Bindings {
    /// Parses `shortcuts.json`, an object of id to labwc key. An unknown id,
    /// a key that is not valid labwc syntax, or malformed JSON is an error.
    pub fn from_overrides(json: &str) -> Result<Bindings, BindingsError> {
        let raw: BTreeMap<ShortcutId, String> =
            serde_json::from_str(json).map_err(|e| BindingsError::Json(e.to_string()))?;
        let mut b = Bindings::default();
        for (id, key) in raw {
            b.set(id, &key).map_err(|e| BindingsError::Key(id, e))?;
        }
        Ok(b)
    }

    pub fn key(&self, id: ShortcutId) -> String {
        self.overrides
            .get(&id)
            .cloned()
            .unwrap_or_else(|| id.default_key().to_string())
    }

    /// Sets the key for `id` (labwc syntax). Setting the default removes the override.
    pub fn set(&mut self, id: ShortcutId, labwc_key: &str) -> Result<(), KeyError> {
        validate_labwc_key(labwc_key)?;
        if labwc_key == id.default_key() {
            self.overrides.remove(&id);
        } else {
            self.overrides.insert(id, labwc_key.to_string());
        }
        Ok(())
    }

    pub fn reset(&mut self, id: ShortcutId) {
        self.overrides.remove(&id);
    }

    pub fn reset_all(&mut self) {
        self.overrides.clear();
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.overrides).unwrap_or_else(|_| "{}".to_string())
    }
}

/// Another shortcut already using `key` (labwc syntax), if any.
pub fn conflicts(b: &Bindings, id: ShortcutId, key: &str) -> Option<ShortcutId> {
    ShortcutId::ALL
        .into_iter()
        .find(|other| *other != id && b.key(*other).eq_ignore_ascii_case(key))
}
