//! labwc configuration overrides (labwc-config(5), 0.9.3): the user's
//! shortcuts, input settings, magnifier, cursor, sticky keys and window
//! animations laid over the
//! package's `rc.xml`, `menu.xml` and `environment`.
//!
//! `rc.xml` is edited as text, at the byte ranges `roxmltree` reports, so the
//! package file's comments and layout survive. Every value written is escaped.
use crate::shortcuts::{Bindings, ShortcutAction, ShortcutId};
use roxmltree::{Document, Node};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const SHELLCTL: &str = "/usr/bin/pikko-shellctl";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CfgError {
    Xml(String),
}

impl fmt::Display for CfgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Xml(e) => write!(f, "rc.xml is not well-formed: {e}"),
        }
    }
}

impl std::error::Error for CfgError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccelProfile {
    Flat,
    Adaptive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickMethod {
    ButtonAreas,
    Clickfinger,
}

/// One device category's settings; `None` leaves the base value alone.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DevicePrefs {
    pub natural_scroll: Option<bool>,
    pub left_handed: Option<bool>,
    /// -1.0 to 1.0.
    pub pointer_speed: Option<f64>,
    pub accel_profile: Option<AccelProfile>,
    pub tap: Option<bool>,
    pub disable_while_typing: Option<bool>,
    pub click_method: Option<ClickMethod>,
}

/// `touchpad` is labwc's `touchpad` category, `mouse` its `non-touch` one.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LibinputPrefs {
    pub touchpad: DevicePrefs,
    pub mouse: DevicePrefs,
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c => o.push(c),
        }
    }
    o
}

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

/// One step down the element tree: a tag, optionally with one attribute.
#[derive(Clone, Copy)]
struct Step<'a> {
    name: &'a str,
    attr: Option<(&'a str, &'a str)>,
}

fn step<'a>(name: &'a str) -> Step<'a> {
    Step { name, attr: None }
}

impl Step<'_> {
    fn matches(&self, n: &Node) -> bool {
        n.is_element()
            && n.tag_name().name() == self.name
            && self.attr.is_none_or(|(k, v)| n.attribute(k) == Some(v))
    }

    fn open(&self) -> String {
        match self.attr {
            Some((k, v)) => format!("<{} {}=\"{}\">", self.name, k, esc(v)),
            None => format!("<{}>", self.name),
        }
    }
}

fn find<'a, 'i>(root: Node<'a, 'i>, path: &[Step]) -> Option<Node<'a, 'i>> {
    let mut cur = root;
    for s in path {
        cur = cur.children().find(|n| s.matches(n))?;
    }
    Some(cur)
}

fn nest(path: &[Step], inner: &str) -> String {
    let mut out = inner.to_string();
    for s in path.iter().rev() {
        out = format!("{}{}</{}>", s.open(), out, s.name);
    }
    out
}

/// Inserts `xml` as the last child of the element at `parent`, creating the
/// missing elements on the way. Returns `rc` unchanged if it does not parse.
fn insert_into(rc: &str, parent: &[Step], xml: &str) -> String {
    let Ok(doc) = Document::parse(rc) else {
        return rc.to_string();
    };
    let mut cur = doc.root_element();
    let mut used = 0;
    for s in parent {
        match cur.children().find(|n| s.matches(n)) {
            Some(n) => {
                cur = n;
                used += 1;
            }
            None => break,
        }
    }
    let payload = nest(&parent[used..], xml);
    let r = cur.range();
    let text = &rc[r.clone()];
    let mut out = String::with_capacity(rc.len() + payload.len() + 8);
    if let Some(open) = text.strip_suffix("/>") {
        // `<keyboard />`: open it up.
        out.push_str(&rc[..r.start]);
        out.push_str(open.trim_end());
        out.push('>');
        out.push_str(&payload);
        out.push_str(&format!("</{}>", cur.tag_name().name()));
        out.push_str(&rc[r.end..]);
    } else {
        let close = r.start + text.rfind("</").unwrap_or(text.len());
        out.push_str(&rc[..close]);
        out.push_str("  ");
        out.push_str(&payload);
        out.push('\n');
        out.push_str(&rc[close..]);
    }
    out
}

/// Sets the text of the element at `path` (the last step is a leaf), adding it
/// if absent. `value` must already be escaped.
fn upsert(rc: &str, path: &[Step], value: &str) -> String {
    let Ok(doc) = Document::parse(rc) else {
        return rc.to_string();
    };
    let (leaf, parent) = path.split_last().expect("path is not empty");
    let leaf_xml = format!("<{0}>{1}</{0}>", leaf.name, value);
    if let Some(n) = find(doc.root_element(), path) {
        let r = n.range();
        return format!("{}{}{}", &rc[..r.start], leaf_xml, &rc[r.end..]);
    }
    insert_into(rc, parent, &leaf_xml)
}

/// Removes every `<keybind key="...">` under `<keyboard>` for which `gone` is true.
fn remove_keybinds(rc: &str, gone: impl Fn(&str) -> bool) -> String {
    let Ok(doc) = Document::parse(rc) else {
        return rc.to_string();
    };
    let mut ranges: Vec<_> = doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("keyboard"))
        .flat_map(|k| k.children().filter(|n| n.has_tag_name("keybind")))
        .filter(|n| n.attribute("key").is_some_and(&gone))
        .map(|n| n.range())
        .collect();
    ranges.sort_by_key(|r| std::cmp::Reverse(r.start));
    let mut out = rc.to_string();
    for r in ranges {
        out.replace_range(r, "");
    }
    out
}

fn keybind_xml(key: &str, id: ShortcutId) -> String {
    let action = match id.action() {
        ShortcutAction::Shellctl(verb) => {
            format!("<action name=\"Execute\" command=\"{SHELLCTL} {verb}\" />")
        }
        ShortcutAction::Labwc(name, Some((k, v))) => {
            format!(
                "<action name=\"{}\" {}=\"{}\" />",
                esc(name),
                esc(k),
                esc(v)
            )
        }
        ShortcutAction::Labwc(name, None) => format!("<action name=\"{}\" />", esc(name)),
    };
    format!("<keybind key=\"{}\">{}</keybind>", esc(key), action)
}

/// For every id whose key differs from its default: removes the base keybind
/// on the default key (and any base keybind already on the new key) and adds
/// one on the new key running the id's action.
pub fn apply_shortcuts(base_rc: &str, b: &Bindings) -> Result<String, CfgError> {
    Document::parse(base_rc).map_err(|e| CfgError::Xml(e.to_string()))?;
    let changed: Vec<ShortcutId> = ShortcutId::ALL
        .into_iter()
        .filter(|id| b.key(*id) != id.default_key())
        .collect();
    if changed.is_empty() {
        return Ok(base_rc.to_string());
    }
    let mut rc = remove_keybinds(base_rc, |k| {
        changed
            .iter()
            .any(|id| k == id.default_key() || k == b.key(*id))
    });
    for id in changed {
        rc = insert_into(&rc, &[step("keyboard")], &keybind_xml(&b.key(id), id));
    }
    Ok(rc)
}

fn device_settings(d: &DevicePrefs) -> Vec<(&'static str, String)> {
    let mut v = Vec::new();
    if let Some(x) = d.natural_scroll {
        v.push(("naturalScroll", yes_no(x).to_string()));
    }
    if let Some(x) = d.left_handed {
        v.push(("leftHanded", yes_no(x).to_string()));
    }
    if let Some(x) = d.pointer_speed.filter(|x| x.is_finite()) {
        v.push(("pointerSpeed", format!("{}", x.clamp(-1.0, 1.0))));
    }
    if let Some(x) = d.accel_profile {
        let s = match x {
            AccelProfile::Flat => "flat",
            AccelProfile::Adaptive => "adaptive",
        };
        v.push(("accelProfile", s.to_string()));
    }
    if let Some(x) = d.tap {
        v.push(("tap", yes_no(x).to_string()));
    }
    if let Some(x) = d.disable_while_typing {
        v.push(("disableWhileTyping", yes_no(x).to_string()));
    }
    if let Some(x) = d.click_method {
        let s = match x {
            ClickMethod::ButtonAreas => "buttonAreas",
            ClickMethod::Clickfinger => "clickfinger",
        };
        v.push(("clickMethod", s.to_string()));
    }
    v
}

/// Writes `<libinput><device category="touchpad|non-touch">` settings; values
/// that are `None` leave the base file's own setting alone.
pub fn apply_libinput(rc: &str, l: &LibinputPrefs) -> String {
    let mut out = rc.to_string();
    for (category, d) in [("touchpad", &l.touchpad), ("non-touch", &l.mouse)] {
        for (name, value) in device_settings(d) {
            let path = [
                step("libinput"),
                Step {
                    name: "device",
                    attr: Some(("category", category)),
                },
                step(name),
            ];
            out = upsert(&out, &path, &value);
        }
    }
    out
}

/// Whether `text` is well-formed XML.
pub fn is_well_formed(text: &str) -> bool {
    Document::parse(text).is_ok()
}

/// Sets `<magnifier><initScale>`.
pub fn apply_magnifier(rc: &str, scale: f64) -> String {
    if !scale.is_finite() {
        return rc.to_string();
    }
    upsert(
        rc,
        &[step("magnifier"), step("initScale")],
        &format!("{scale}"),
    )
}

/// Sets `<keyboard><stickyKeys>`.
pub fn apply_sticky(rc: &str, on: bool) -> String {
    upsert(rc, &[step("keyboard"), step("stickyKeys")], yes_no(on))
}

/// Sets `<theme><animations>`: pikko-labwc's window open, close and minimise
/// animations. Reduce motion turns them off.
pub fn apply_animations(rc: &str, on: bool) -> String {
    upsert(rc, &[step("theme"), step("animations")], yes_no(on))
}

/// The cursor lines for labwc's `environment` file. The theme keeps only
/// characters a theme name can have, so it can never add a line.
pub fn environment(cursor_size: i64, cursor_theme: &str) -> String {
    let theme: String = cursor_theme
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    let theme = if theme.is_empty() {
        "Yaru".to_string()
    } else {
        theme
    };
    format!(
        "XCURSOR_SIZE={}\nXCURSOR_THEME={}\n",
        cursor_size.clamp(8, 256),
        theme
    )
}

const OVERRIDE_KEYBOARD_SETTINGS: [&str; 5] = [
    "repeatRate",
    "repeatDelay",
    "numlock",
    "layoutScope",
    "stickyKeys",
];

/// A keybind from the user's override is kept unless it runs something other
/// than a fixed `pikko-shellctl` verb (the package's own rule for programs).
fn keybind_allowed(n: &Node) -> bool {
    n.attribute("key").is_some_and(|k| !k.is_empty())
        && n.descendants()
            .filter(|d| d.has_tag_name("action"))
            .all(|a| {
                a.attribute("name") != Some("Execute")
                    || a.attribute("command")
                        .is_some_and(|c| c.starts_with(&format!("{SHELLCTL} ")))
            })
}

fn leaf_text(n: &Node) -> Option<String> {
    (!n.children().any(|c| c.is_element())).then(|| n.text().unwrap_or("").trim().to_string())
}

/// Applies the user's `rc.override.xml`. Only `<libinput>`, `<keyboard>`,
/// `<magnifier>` and `<keybind>` count; everything else is dropped. A file
/// that does not parse is ignored.
fn apply_override(rc: &str, over: &str) -> String {
    let Ok(od) = Document::parse(over) else {
        return rc.to_string();
    };
    let mut out = rc.to_string();
    let add_keybind = |out: &mut String, n: &Node| {
        if keybind_allowed(n) {
            let key = n.attribute("key").unwrap_or_default().to_string();
            *out = remove_keybinds(out, |k| k == key);
            let raw = &over[n.range()];
            *out = insert_into(out, &[step("keyboard")], raw);
        }
    };
    for top in od.root_element().children().filter(|n| n.is_element()) {
        match top.tag_name().name() {
            "libinput" => {
                for dev in top.children().filter(|n| n.has_tag_name("device")) {
                    let Some(cat) = dev.attribute("category") else {
                        continue;
                    };
                    for s in dev.children().filter(|n| n.is_element()) {
                        if let Some(v) = leaf_text(&s) {
                            let path = [
                                step("libinput"),
                                Step {
                                    name: "device",
                                    attr: Some(("category", cat)),
                                },
                                step(s.tag_name().name()),
                            ];
                            out = upsert(&out, &path, &esc(&v));
                        }
                    }
                }
            }
            "magnifier" => {
                for s in top.children().filter(|n| n.is_element()) {
                    if let Some(v) = leaf_text(&s) {
                        out = upsert(
                            &out,
                            &[step("magnifier"), step(s.tag_name().name())],
                            &esc(&v),
                        );
                    }
                }
            }
            "keyboard" => {
                for s in top.children().filter(|n| n.is_element()) {
                    let name = s.tag_name().name();
                    if name == "keybind" {
                        add_keybind(&mut out, &s);
                    } else if let (true, Some(v)) =
                        (OVERRIDE_KEYBOARD_SETTINGS.contains(&name), leaf_text(&s))
                    {
                        out = upsert(&out, &[step("keyboard"), step(name)], &esc(&v));
                    }
                }
            }
            "keybind" => add_keybind(&mut out, &top),
            _ => {}
        }
    }
    out
}

fn read_user(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

#[allow(clippy::too_many_arguments)]
fn compose_files(
    pkg_dir: &Path,
    user_dir: &Path,
    b: &Bindings,
    l: &LibinputPrefs,
    magnifier: f64,
    cursor: (i64, &str),
    sticky: bool,
    animations: bool,
) -> io::Result<[(&'static str, String); 3]> {
    let invalid = |e: CfgError| io::Error::new(io::ErrorKind::InvalidData, e);
    let base = fs::read_to_string(pkg_dir.join("rc.xml"))?;
    let menu = fs::read_to_string(pkg_dir.join("menu.xml"))?;
    let env_base = fs::read_to_string(pkg_dir.join("environment"))?;

    // The caller's bindings, with the user's file laid over them. A file that
    // is missing or corrupt changes nothing (one log line for the corrupt case).
    let mut bindings = b.clone();
    if let Some(json) = read_user(&user_dir.join("shortcuts.json")) {
        match Bindings::from_overrides(&json) {
            Ok(user) => {
                for id in ShortcutId::ALL {
                    if user.key(id) != id.default_key() {
                        let _ = bindings.set(id, &user.key(id));
                    }
                }
            }
            Err(e) => eprintln!("pikko-syscore: ignoring shortcuts.json: {e}"),
        }
    }

    let mut rc = apply_shortcuts(&base, &bindings).map_err(invalid)?;
    rc = apply_libinput(&rc, l);
    rc = apply_magnifier(&rc, magnifier);
    rc = apply_sticky(&rc, sticky);
    rc = apply_animations(&rc, animations);
    if let Some(over) = read_user(&user_dir.join("rc.override.xml")) {
        if Document::parse(&over).is_err() {
            eprintln!("pikko-syscore: ignoring rc.override.xml: not well-formed");
        }
        rc = apply_override(&rc, &over);
    }
    Document::parse(&rc).map_err(|e| invalid(CfgError::Xml(e.to_string())))?;

    let mut env: String = env_base
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            !t.starts_with("XCURSOR_SIZE=") && !t.starts_with("XCURSOR_THEME=")
        })
        .map(|l| format!("{l}\n"))
        .collect();
    env.push_str(&environment(cursor.0, cursor.1));
    Ok([("rc.xml", rc), ("menu.xml", menu), ("environment", env)])
}

fn absolute(p: &Path) -> io::Result<PathBuf> {
    if p.is_absolute() {
        Ok(p.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(p))
    }
}

/// The single implementation of the override merge. Writes
/// `out_dir/{rc.xml,menu.xml,environment}` from the package's three files plus
/// the user's `shortcuts.json` and `rc.override.xml`, into a temporary
/// directory that then replaces `out_dir`. Never writes into `pkg_dir`.
///
/// `b` is the caller's bindings; a valid `shortcuts.json` in `user_dir` is laid
/// over them. A corrupt one is ignored.
#[allow(clippy::too_many_arguments)]
pub fn compose_dir(
    pkg_dir: &Path,
    user_dir: &Path,
    out_dir: &Path,
    b: &Bindings,
    l: &LibinputPrefs,
    magnifier: f64,
    cursor: (i64, &str),
    sticky: bool,
    animations: bool,
) -> io::Result<()> {
    let out_abs = absolute(out_dir)?;
    let pkg_abs = absolute(pkg_dir)?;
    let pkg_real = pkg_abs.canonicalize().unwrap_or(pkg_abs);
    // Resolve symlinks in the part of the output path that exists.
    let out_real = match (
        out_abs.parent().and_then(|p| p.canonicalize().ok()),
        out_abs.file_name(),
    ) {
        (Some(p), Some(n)) => p.join(n),
        _ => out_abs.clone(),
    };
    if out_real.starts_with(&pkg_real) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the output directory must not be inside the package directory",
        ));
    }
    let files = compose_files(
        pkg_dir, user_dir, b, l, magnifier, cursor, sticky, animations,
    )?;

    let parent = out_abs
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "output has no parent"))?;
    fs::create_dir_all(parent)?;
    let name = out_abs
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("labwc");
    let pid = std::process::id();
    let tmp = parent.join(format!(".{name}.new-{pid}"));
    let old = parent.join(format!(".{name}.old-{pid}"));
    let _ = fs::remove_dir_all(&tmp);
    let result = (|| {
        fs::create_dir(&tmp)?;
        for (file, text) in &files {
            fs::write(tmp.join(file), text)?;
        }
        let had_old = out_abs.exists();
        if had_old {
            let _ = fs::remove_dir_all(&old);
            fs::rename(&out_abs, &old)?;
        }
        if let Err(e) = fs::rename(&tmp, &out_abs) {
            if had_old {
                let _ = fs::rename(&old, &out_abs);
            }
            return Err(e);
        }
        if had_old {
            let _ = fs::remove_dir_all(&old);
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&tmp);
    }
    result
}
