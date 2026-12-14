//! Output profiles (design 9.2.12, part 1): remembered display layouts,
//! like kanshi's but in the shell.
//!
//! - A monitor is known by `make|model|serial` ([`Head::key`]); a set of
//!   monitors by its heads' keys, sorted and joined with `;` ([`set_key`]).
//! - [`Profiles`] keeps one layout per set in `~/.config/pikko/displays.json`
//!   ([`DISPLAYS_FILE`], private to the user): per head `enabled`, `x`, `y`,
//!   `scale`, `mode` (`null`: the compositor's), `main` and `mirror_of`.
//! - [`Profiles::plan`]: a remembered set applies as it was. Anything else
//!   extends to the right of the main display (the internal screen when
//!   there is one), each screen at its scale ([`suggest_scale`] from its
//!   physical size, or the one it had in another set); a monitor never
//!   seen before is asked about with the first-plug card.
//! - The card's answers ([`Layout::choose`]), "Make monitor the main
//!   display" ([`Layout::make_main`]) and "Monitor is on the left/right"
//!   ([`Layout::set_side`]) are remembered for that set.
//! - [`Screens`] follows the screens plugged in and the card for the host
//!   (several new monitors at once are asked about in turn).
//!
//! Part 2 (Task 26):
//! - Mirror: a head with `mirror_of` shows that screen through `wl-mirror`
//!   ([`mirror_args`]: a fixed argv, both names checked against the heads
//!   plugged in now), only while mirroring ([`Layout::mirrors`]).
//! - Present ([`Layout::present_on`]): the monitor extends (never mirrors)
//!   and the host holds notifications while presenting.
//! - The lid ([`with_lid`]): closed while another screen is on, the
//!   laptop's own screen is turned off; opened, the layout is as it was.
//!   Only the lid-open layout is remembered.
//! - Unplugging: [`moved_windows`] counts the windows that were on that
//!   screen alone ([`WindowMoves`] keeps those the compositor moved a
//!   moment before it said the screen went), and [`moved_toast`] says
//!   where they went.
//! - Each remembered set keeps when it was last used; past [`MAX_SETS`]
//!   the least recently used one is forgotten.
//!
//! Make, model and serial are outside text (a monitor's EDID): they are
//! made plain for keys and labels and never shown as markup. A file that
//! can't be read as profiles is ignored, not fatal: the screens are planned
//! as if never seen, and the next change writes it again.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pikko_bridge::{FirstPlugView, PlugChoice, Side};
use serde::{Deserialize, Deserializer, Serialize};

use crate::clip::{read_capped, write_private};
use crate::menubar::plain_text;
use crate::toplevel::{Toplevel, ToplevelEvent, ToplevelId};

/// The profiles file, under `$XDG_CONFIG_HOME` (`~/.config`).
pub const DISPLAYS_FILE: &str = "pikko/displays.json";
/// The largest profiles file read.
pub const MAX_FILE: usize = 256 * 1024;
/// How many sets of screens are remembered.
pub const MAX_SETS: usize = 64;
/// The scales a remembered layout may have; anything else is replaced by
/// the suggested one.
pub const MIN_SCALE: f64 = 0.5;
pub const MAX_SCALE: f64 = 4.0;
/// How far from the origin a remembered screen may be placed.
pub const MAX_POSITION: i32 = 32_768;
/// The longest make, model or serial kept in a key, and the longest label.
pub const MAX_FIELD: usize = 64;
pub const MAX_LABEL: usize = 40;

/// The words for a call about a screen that isn't plugged in now.
pub const NOT_CONNECTED: &str = "That screen isn't connected any more.";
/// Why [`Screens::reload`] ignored the profiles file (for the log).
pub const DISPLAYS_UNREADABLE: &str = "the screen layouts file can't be read";
pub const DISPLAYS_NO_LAYOUT: &str = "the screen layouts file has no layout for these screens";
/// The words for a change that can't be made to the screens as they are.
pub const CANT_ARRANGE: &str = "Plutos can't arrange that screen that way.";

/// The mirroring program: the only one the screens start, with a fixed argv
/// ([`mirror_args`]).
pub const WL_MIRROR: &str = "/usr/bin/wl-mirror";
/// The app id wl-mirror gives its window (seen in the rig: wl-mirror 0.18).
pub const WL_MIRROR_APP_ID: &str = "at.yrlf.wl_mirror";
/// A wl-mirror that stops by itself is started again after
/// [`MIRROR_FIRST_RETRY`], doubling up to [`MIRROR_MAX_RETRY`]; after
/// [`MIRROR_MAX_QUICK`] stops in a row that each came within
/// [`MIRROR_STEADY`] of starting, it is left stopped until it is wanted
/// afresh.
pub const MIRROR_FIRST_RETRY: Duration = Duration::from_millis(500);
pub const MIRROR_MAX_RETRY: Duration = Duration::from_secs(8);
pub const MIRROR_STEADY: Duration = Duration::from_secs(30);
pub const MIRROR_MAX_QUICK: u32 = 5;
/// How long after a window left a screen it still counts as that screen's
/// when the screen goes (the compositor may move windows off a screen a
/// moment before it reports the screen gone).
/// Short: a window the user moved off a screen just before unplugging it
/// would otherwise count too.
pub const MOVE_GRACE: Duration = Duration::from_secs(1);
/// The most windows [`WindowMoves`] keeps.
const MAX_MOVES: usize = 256;

/// One of a head's modes: its size in pixels and refresh rate (mHz).
/// `preferred` and `current` are what the compositor says now; only the
/// size and rate are remembered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub refresh_mhz: u32,
    #[serde(skip)]
    pub preferred: bool,
    #[serde(skip)]
    pub current: bool,
}

/// A monitor connected now (enabled or not), as wlr-output-management
/// reports it. `name` is the connector (`eDP-1`, `HEADLESS-2`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Head {
    pub name: String,
    pub make: String,
    pub model: String,
    pub serial: String,
    pub phys_mm: (u32, u32),
    pub modes: Vec<Mode>,
    pub internal: bool,
}

impl Head {
    /// `make|model|serial`, each made plain and short, with `|` and `;`
    /// replaced so a field can't forge another key.
    pub fn key(&self) -> String {
        [&self.make, &self.model, &self.serial]
            .map(|f| key_field(f))
            .join("|")
    }

    /// The name the card shows: the model, else the make, else "Monitor".
    pub fn label(&self) -> String {
        [&self.model, &self.make]
            .iter()
            .map(|f| plain_text(f, MAX_LABEL))
            .find(|f| !f.is_empty())
            .unwrap_or_else(|| "Monitor".to_owned())
    }

    /// What people call it: "laptop screen" for the built-in panel, else
    /// its label.
    pub fn screen_name(&self) -> String {
        if self.internal {
            "laptop screen".to_owned()
        } else {
            self.label()
        }
    }

    /// Its size in pixels now: the current mode, else the preferred one,
    /// else the first listed.
    pub fn size(&self) -> Option<(u32, u32)> {
        self.modes
            .iter()
            .find(|m| m.current)
            .or_else(|| self.modes.iter().find(|m| m.preferred))
            .or_else(|| self.modes.first())
            .map(|m| (m.width, m.height))
    }

    /// Whether it is on now (the compositor reports a mode in use).
    pub fn is_on(&self) -> bool {
        self.modes.iter().any(|m| m.current)
    }

    /// The scale suggested for it.
    fn suggested_scale(&self) -> f64 {
        let width = self.size().map_or(0, |s| s.0);
        suggest_scale(width, self.phys_mm.0)
    }
}

fn key_field(f: &str) -> String {
    plain_text(f, MAX_FIELD).replace(['|', ';'], "_")
}

/// Whether a connector is a built-in panel (a laptop's screen).
pub fn is_internal(connector: &str) -> bool {
    ["eDP", "LVDS", "DSI"]
        .iter()
        .any(|p| connector.starts_with(p))
}

/// The scale for a screen `px_w` pixels and `mm_w` millimetres wide: its
/// dots per inch over 110, to the nearest quarter, from 1 to 3. 1 when the
/// width isn't known.
pub fn suggest_scale(px_w: u32, mm_w: u32) -> f64 {
    if px_w == 0 || mm_w == 0 {
        return 1.0;
    }
    let dpi = f64::from(px_w) / (f64::from(mm_w) / 25.4);
    let quarter = (dpi / 110.0 * 4.0).round() / 4.0;
    quarter.clamp(1.0, 3.0)
}

/// Each head's connector name and key, by connector name. Identical
/// monitors without serial numbers share a key: the second and later (in
/// connector order) get `#2`, `#3`… so each still has one of its own.
pub fn head_keys(heads: &[Head]) -> Vec<(String, String)> {
    let mut sorted: Vec<&Head> = heads.iter().collect();
    sorted.sort_by(|a, b| connector_order(&a.name, &b.name));
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    sorted
        .into_iter()
        .map(|h| {
            let key = h.key();
            let n = seen.entry(key.clone()).or_insert(0);
            *n += 1;
            let key = if *n == 1 { key } else { format!("{key}#{n}") };
            (h.name.clone(), key)
        })
        .collect()
}

/// Connector names in natural order: runs of digits compare as numbers
/// (`DP-9` before `DP-10`), the rest byte by byte.
pub fn connector_order(a: &str, b: &str) -> Ordering {
    fn parts(s: &str) -> Vec<(bool, &str)> {
        let mut out = Vec::new();
        let b = s.as_bytes();
        let mut start = 0;
        for i in 1..=b.len() {
            if i == b.len() || b[i].is_ascii_digit() != b[start].is_ascii_digit() {
                out.push((b[start].is_ascii_digit(), &s[start..i]));
                start = i;
            }
        }
        out
    }
    let (pa, pb) = (parts(a), parts(b));
    for (x, y) in pa.iter().zip(pb.iter()) {
        let o = match (x, y) {
            ((true, x), (true, y)) => {
                let (x, y) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
                x.len().cmp(&y.len()).then_with(|| x.cmp(y))
            }
            ((_, x), (_, y)) => x.cmp(y),
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    pa.len().cmp(&pb.len()).then_with(|| a.cmp(b))
}

/// The key of a set of heads: their keys, sorted, joined with `;`.
pub fn set_key(heads: &[Head]) -> String {
    let mut keys: Vec<String> = head_keys(heads).into_iter().map(|(_, k)| k).collect();
    keys.sort();
    keys.join(";")
}

/// The most heads and modes per head `Shell1.Heads()` carries or Settings
/// accepts back.
pub const MAX_WIRE_HEADS: usize = 16;
pub const MAX_WIRE_MODES: usize = 256;

/// A mode on the wire (`Shell1.Heads()`): unlike [`Mode`] in the profiles
/// file, it carries what the compositor says now (`preferred`, `current`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireMode {
    width: u32,
    height: u32,
    refresh_mhz: u32,
    preferred: bool,
    current: bool,
}

/// A head on the wire. Text fields are outside text (a monitor's EDID) and
/// are made plain again on the way in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireHead {
    name: String,
    make: String,
    model: String,
    serial: String,
    phys_mm: (u32, u32),
    modes: Vec<WireMode>,
    internal: bool,
}

/// The heads as `Shell1.Heads()` returns them: a JSON array.
pub fn heads_to_json(heads: &[Head]) -> String {
    let wire: Vec<WireHead> = heads
        .iter()
        .take(MAX_WIRE_HEADS)
        .map(|h| WireHead {
            name: h.name.clone(),
            make: h.make.clone(),
            model: h.model.clone(),
            serial: h.serial.clone(),
            phys_mm: h.phys_mm,
            modes: h
                .modes
                .iter()
                .take(MAX_WIRE_MODES)
                .map(|m| WireMode {
                    width: m.width,
                    height: m.height,
                    refresh_mhz: m.refresh_mhz,
                    preferred: m.preferred,
                    current: m.current,
                })
                .collect(),
            internal: h.internal,
        })
        .collect();
    serde_json::to_string(&wire).unwrap_or_else(|_| "[]".to_owned())
}

/// The heads in `Shell1.Heads()`'s reply. `None` when it isn't the array
/// [`heads_to_json`] writes (or has too many heads or modes); names and
/// EDID text are made plain and short, as the shell's own are.
pub fn heads_from_json(json: &str) -> Option<Vec<Head>> {
    if json.len() > MAX_FILE {
        return None;
    }
    let wire: Vec<WireHead> = serde_json::from_str(json).ok()?;
    if wire.len() > MAX_WIRE_HEADS || wire.iter().any(|h| h.modes.len() > MAX_WIRE_MODES) {
        return None;
    }
    Some(
        wire.into_iter()
            .map(|h| Head {
                name: plain_text(&h.name, MAX_FIELD),
                make: plain_text(&h.make, MAX_FIELD),
                model: plain_text(&h.model, MAX_FIELD),
                serial: plain_text(&h.serial, MAX_FIELD),
                phys_mm: h.phys_mm,
                modes: h
                    .modes
                    .into_iter()
                    .map(|m| Mode {
                        width: m.width,
                        height: m.height,
                        refresh_mhz: m.refresh_mhz,
                        preferred: m.preferred,
                        current: m.current,
                    })
                    .collect(),
                internal: h.internal,
            })
            .collect(),
    )
}

/// How one head is set up in a layout (what is remembered for it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeadConfig {
    pub enabled: bool,
    pub x: i32,
    pub y: i32,
    pub scale: f64,
    /// `None`: the mode the compositor picks.
    #[serde(default)]
    pub mode: Option<Mode>,
    #[serde(default)]
    pub main: bool,
    /// The key of the head it shows (mirroring), if any.
    #[serde(default)]
    pub mirror_of: Option<String>,
}

/// One head in a layout: its connector, its key, how it is set up, and
/// its size in pixels (for placing the others beside it).
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub name: String,
    pub key: String,
    pub config: HeadConfig,
    pub px: (u32, u32),
}

impl Placed {
    /// Its width in the layout (logical pixels).
    fn logical_width(&self) -> i32 {
        let w = (f64::from(self.px.0) / self.config.scale).ceil();
        w.clamp(1.0, f64::from(MAX_POSITION)) as i32
    }
}

/// Every head connected now and how it is to be set up.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layout {
    pub heads: Vec<Placed>,
}

impl Layout {
    pub fn get(&self, name: &str) -> Option<&Placed> {
        self.heads.iter().find(|p| p.name == name)
    }

    /// The main display's connector (the dock's screen).
    pub fn main(&self) -> Option<&str> {
        self.heads
            .iter()
            .find(|p| p.config.main && p.config.enabled)
            .map(|p| p.name.as_str())
    }

    fn enabled(&self, name: &str) -> bool {
        self.get(name).is_some_and(|p| p.config.enabled)
    }

    /// The same layout with `name` as the main display. `None` unless it
    /// is connected, on and not mirroring.
    pub fn make_main(&self, name: &str) -> Option<Layout> {
        let p = self.get(name)?;
        if !p.config.enabled || p.config.mirror_of.is_some() {
            return None;
        }
        let mut l = self.clone();
        for p in &mut l.heads {
            p.config.main = p.name == name;
        }
        Some(l)
    }

    /// The screens that are on, left to right.
    fn row(&self) -> Vec<String> {
        let mut on: Vec<&Placed> = self.heads.iter().filter(|p| p.config.enabled).collect();
        on.sort_by(|a, b| (a.config.x, &a.name).cmp(&(b.config.x, &b.name)));
        on.into_iter().map(|p| p.name.clone()).collect()
    }

    /// Places `row` side by side from x = 0, top edges at 0.
    fn pack(&mut self, row: &[String]) {
        let mut x = 0;
        for name in row {
            if let Some(p) = self.heads.iter_mut().find(|p| &p.name == name) {
                p.config.x = x;
                p.config.y = 0;
                x = x.saturating_add(p.logical_width()).min(MAX_POSITION);
            }
        }
    }

    /// Which side of the other screens `name` is on: left when it is the
    /// leftmost of two or more screens, else right.
    pub fn side(&self, name: &str) -> Option<Side> {
        if !self.enabled(name) {
            return None;
        }
        let row = self.row();
        Some(if row.len() > 1 && row[0] == name {
            Side::Left
        } else {
            Side::Right
        })
    }

    /// The same layout with `name` to the left (first) or the right (last)
    /// of the other screens that are on. `None` unless it is on.
    pub fn set_side(&self, name: &str, side: Side) -> Option<Layout> {
        if !self.enabled(name) {
            return None;
        }
        let mut row: Vec<String> = self.row().into_iter().filter(|n| n != name).collect();
        match side {
            Side::Left => row.insert(0, name.to_owned()),
            Side::Right => row.push(name.to_owned()),
        }
        let mut l = self.clone();
        l.pack(&row);
        Some(l)
    }

    /// The first-plug card's answer for `name`. Extend: on, beside the
    /// others (at the right when it was off). Mirror: the same, showing the
    /// main display (shown by wl-mirror, Task 26). Only the monitor: it is
    /// the one screen on, and main. `None` when it isn't connected, or
    /// would mirror itself.
    pub fn choose(&self, name: &str, choice: PlugChoice) -> Option<Layout> {
        self.get(name)?;
        let mut l = self.clone();
        match choice {
            PlugChoice::Extend | PlugChoice::Mirror => {
                let mirror_of = match choice {
                    PlugChoice::Mirror => {
                        let main = self.main().filter(|m| *m != name)?;
                        Some(self.get(main)?.key.clone())
                    }
                    _ => None,
                };
                if !self.enabled(name) {
                    let mut row = self.row();
                    row.push(name.to_owned());
                    let p = l.heads.iter_mut().find(|p| p.name == name)?;
                    p.config.enabled = true;
                    l.pack(&row);
                }
                let p = l.heads.iter_mut().find(|p| p.name == name)?;
                p.config.mirror_of = mirror_of;
                if l.main().is_none() {
                    l = l.make_main(name)?;
                }
            }
            PlugChoice::OnlyMonitor => {
                for p in &mut l.heads {
                    let me = p.name == name;
                    p.config.enabled = me;
                    p.config.main = me;
                    p.config.mirror_of = None;
                    if me {
                        p.config.x = 0;
                        p.config.y = 0;
                    }
                }
            }
        }
        Some(l)
    }

    /// The screens that show another (mirroring), as `(target, source)`
    /// connector pairs: a head that is on with `mirror_of` naming another
    /// head that is on.
    pub fn mirrors(&self) -> Vec<(String, String)> {
        self.heads
            .iter()
            .filter(|p| p.config.enabled)
            .filter_map(|p| {
                let key = p.config.mirror_of.as_ref()?;
                let source = self
                    .heads
                    .iter()
                    .find(|s| &s.key == key && s.config.enabled && s.name != p.name)?;
                Some((p.name.clone(), source.name.clone()))
            })
            .collect()
    }

    /// Two or more screens on, each showing its own part of the desktop.
    pub fn extended(&self) -> bool {
        let mirrored: Vec<String> = self.mirrors().into_iter().map(|(t, _)| t).collect();
        self.heads
            .iter()
            .filter(|p| p.config.enabled && !mirrored.contains(&p.name))
            .count()
            >= 2
    }

    /// Presenting on `name`: it extends the desktop (turned on beside the
    /// others, or no longer mirroring). `None` for the main display or a
    /// screen that isn't connected.
    pub fn present_on(&self, name: &str) -> Option<Layout> {
        if self.main() == Some(name) {
            return None;
        }
        self.choose(name, PlugChoice::Extend)
    }

    /// Where the menu bar's "Present" presents: the screen it was chosen
    /// on (`from`), unless that is the main display; then the first other
    /// screen on, left to right (else any other screen connected).
    pub fn present_target(&self, from: Option<&str>) -> Option<String> {
        let main = self.main()?;
        if let Some(from) = from
            && from != main
            && self.get(from).is_some()
        {
            return Some(from.to_owned());
        }
        self.row().into_iter().find(|n| n != main).or_else(|| {
            self.heads
                .iter()
                .find(|p| p.name != main)
                .map(|p| p.name.clone())
        })
    }
}

/// `layout` with the lid `lid_closed`: closed while a screen other than the
/// laptop's own is on, the laptop's screen is turned off (the others close
/// up from x = 0, one of them main, none mirroring it). Open, or with no
/// other screen on, `layout` as it is.
pub fn with_lid(layout: &Layout, lid_closed: bool) -> Layout {
    let external_on = layout
        .heads
        .iter()
        .any(|p| p.config.enabled && !is_internal(&p.name));
    if !lid_closed || !external_on {
        return layout.clone();
    }
    let internal: Vec<String> = layout
        .heads
        .iter()
        .filter(|p| is_internal(&p.name))
        .map(|p| p.key.clone())
        .collect();
    let mut l = layout.clone();
    for p in &mut l.heads {
        if is_internal(&p.name) {
            p.config.enabled = false;
            p.config.main = false;
        } else if p
            .config
            .mirror_of
            .as_ref()
            .is_some_and(|k| internal.contains(k))
        {
            p.config.mirror_of = None;
        }
    }
    let row = l.row();
    if l.main().is_none()
        && let Some(first) = row.first()
        && let Some(main) = l.make_main(first)
    {
        l = main;
    }
    l.pack(&row);
    l
}

/// wl-mirror's argv to show `source` on `target`: `[WL_MIRROR,
/// "--fullscreen-output", target, source]`. `None` unless both are heads
/// plugged in now, and two different ones (a name that would read as an
/// option is never passed).
pub fn mirror_args(heads: &[Head], target: &str, source: &str) -> Option<Vec<String>> {
    let known = |n: &str| !n.is_empty() && !n.starts_with('-') && heads.iter().any(|h| h.name == n);
    if target == source || !known(target) || !known(source) {
        return None;
    }
    Some(vec![
        WL_MIRROR.to_owned(),
        "--fullscreen-output".to_owned(),
        target.to_owned(),
        source.to_owned(),
    ])
}

/// How many of `windows` were on the screen `removed` and on no other (the
/// windows the compositor moves when it goes).
pub fn moved_windows(windows: &[Toplevel], removed: &str) -> usize {
    windows
        .iter()
        .filter(|w| !w.outputs.is_empty() && w.outputs.iter().all(|o| o == removed))
        .count()
}

/// The unplug toast: "1 window moved to the laptop screen", "3 windows
/// moved to the DELL U2720Q" (`to`'s model, made plain and short).
pub fn moved_toast(n: usize, to: &Head) -> String {
    let windows = if n == 1 { "window" } else { "windows" };
    format!("{n} {windows} moved to the {}", to.screen_name())
}

/// The windows that left their only screen a moment ago, so that a screen
/// the compositor reports gone after it moved its windows away still
/// counts them ([`WindowMoves::before_loss`]).
#[derive(Debug, Default)]
pub struct WindowMoves {
    left: Vec<(String, ToplevelId, Instant)>,
}

impl WindowMoves {
    /// A window changed from `before` to `after` at `now`.
    pub fn changed(&mut self, before: &Toplevel, after: &Toplevel, now: Instant) {
        self.left
            .retain(|(_, _, t)| now.saturating_duration_since(*t) < MOVE_GRACE);
        if let [only] = before.outputs.as_slice()
            && !after.outputs.contains(only)
        {
            if self.left.len() >= MAX_MOVES {
                self.left.remove(0);
            }
            self.left.push((only.clone(), after.id, now));
        }
    }

    /// `windows` as they were before the screen `removed` went: those that
    /// left it (their only screen) within [`MOVE_GRACE`] of `now` are back
    /// on it alone.
    pub fn before_loss(&self, windows: &[Toplevel], removed: &str, now: Instant) -> Vec<Toplevel> {
        windows
            .iter()
            .map(|w| {
                let left = self.left.iter().any(|(o, id, t)| {
                    o == removed && *id == w.id && now.saturating_duration_since(*t) < MOVE_GRACE
                });
                if left {
                    Toplevel {
                        outputs: vec![removed.to_owned()],
                        ..w.clone()
                    }
                } else {
                    w.clone()
                }
            })
            .collect()
    }
}

/// wl-mirror's own window, kept off the list of the user's windows (the
/// dock, Windows mode, the front app and the unplug toast all read that
/// list). The foreign-toplevel protocol says nothing of a window's process,
/// so it is known by wl-mirror's app id, and only while the shell runs a
/// wl-mirror: a window taken for it then stays off the list until it closes.
#[derive(Debug, Default)]
pub struct MirrorWindows {
    ids: BTreeSet<ToplevelId>,
}

impl MirrorWindows {
    /// `ev` as the list of the user's windows should see it (`None`:
    /// nothing to change), `mirroring` while a wl-mirror of the shell's
    /// runs.
    pub fn filter(&mut self, ev: ToplevelEvent, mirroring: bool) -> Option<ToplevelEvent> {
        let is_mirror = |t: &Toplevel| mirroring && t.app_id == WL_MIRROR_APP_ID;
        match ev {
            ToplevelEvent::New(t) | ToplevelEvent::Changed(t) if self.ids.contains(&t.id) => None,
            ToplevelEvent::New(t) if is_mirror(&t) => {
                self.ids.insert(t.id);
                None
            }
            // It said what it is after it was listed: off the list.
            ToplevelEvent::Changed(t) if is_mirror(&t) => {
                self.ids.insert(t.id);
                Some(ToplevelEvent::Closed(t.id))
            }
            ToplevelEvent::Closed(id) if self.ids.remove(&id) => None,
            ev => Some(ev),
        }
    }
}

/// When to start a wl-mirror again that stopped by itself (see
/// [`MIRROR_FIRST_RETRY`]).
#[derive(Debug, Default)]
pub struct MirrorRestarts {
    quick: u32,
}

impl MirrorRestarts {
    /// It stopped after running `ran_for`: how long to wait before starting
    /// it again, or `None` to leave it stopped.
    pub fn exited(&mut self, ran_for: Duration) -> Option<Duration> {
        if ran_for >= MIRROR_STEADY {
            self.quick = 0;
        }
        self.quick = self.quick.saturating_add(1);
        if self.quick > MIRROR_MAX_QUICK {
            return None;
        }
        let delay = MIRROR_FIRST_RETRY.saturating_mul(1 << (self.quick - 1).min(16));
        Some(delay.min(MIRROR_MAX_RETRY))
    }

    /// Wanted afresh: the count starts again.
    pub fn reset(&mut self) {
        self.quick = 0;
    }
}

/// What to do with the heads connected now.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    /// A remembered set (or one with no new monitor): set it up so.
    Apply(Layout),
    /// `head` was never seen: set up `default` (extended to the right of
    /// the main display) and ask with the first-plug card.
    AskFirstPlug { head: String, default: Layout },
}

/// One remembered set: when it was last used (seconds since 1970) and how
/// each of its heads is set up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetEntry {
    used: u64,
    heads: BTreeMap<String, HeadConfig>,
}

/// A set as saved now, or as saved before sets kept when they were used.
#[derive(Deserialize)]
#[serde(untagged)]
enum StoredSet {
    Now(SetEntry),
    Before(BTreeMap<String, HeadConfig>),
}

/// The remembered layouts, by set of screens; saved as `{set: {"used":
/// seconds, "heads": {head: HeadConfig}}}` (a file from before `used` is
/// read too, each set as never used).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Profiles {
    sets: BTreeMap<String, SetEntry>,
}

impl<'de> Deserialize<'de> for Profiles {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let stored = BTreeMap::<String, StoredSet>::deserialize(d)?;
        let sets = stored
            .into_iter()
            .map(|(k, v)| {
                let entry = match v {
                    StoredSet::Now(e) => e,
                    StoredSet::Before(heads) => SetEntry { used: 0, heads },
                };
                (k, entry)
            })
            .collect();
        Ok(Profiles { sets })
    }
}

/// Seconds since 1970 now (0 if the clock is before that).
fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Profiles {
    /// The profiles in `bytes`; anything that isn't profiles is ignored
    /// (none), and a remembered set no screen could be used with is
    /// dropped.
    pub fn parse(bytes: &[u8]) -> Profiles {
        let Ok(mut p) = serde_json::from_slice::<Profiles>(bytes) else {
            return Profiles::default();
        };
        p.sets.retain(|set, e| {
            let mut keys: Vec<&str> = e.heads.keys().map(String::as_str).collect();
            keys.sort_unstable();
            !e.heads.is_empty() && keys.join(";") == *set && e.heads.values().any(|c| c.enabled)
        });
        p.forget_beyond_limit(None);
        p
    }

    /// How many sets are remembered.
    pub fn len(&self) -> usize {
        self.sets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sets.is_empty()
    }

    /// Past [`MAX_SETS`], the least recently used sets (never `keep`) are
    /// forgotten.
    fn forget_beyond_limit(&mut self, keep: Option<&str>) {
        while self.sets.len() > MAX_SETS {
            let oldest = self
                .sets
                .iter()
                .filter(|(k, _)| Some(k.as_str()) != keep)
                .min_by_key(|(_, e)| e.used)
                .map(|(k, _)| k.clone());
            match oldest {
                Some(k) => self.sets.remove(&k),
                None => break,
            };
        }
    }

    /// The set `heads` make was used (plugged in) at `now`. True when that
    /// changed what is remembered.
    pub fn used(&mut self, heads: &[Head], now: u64) -> bool {
        match self.sets.get_mut(&set_key(heads)) {
            Some(e) if e.used != now => {
                e.used = now;
                true
            }
            _ => false,
        }
    }

    /// The profiles saved at `path` (none if it is missing, unreadable,
    /// too big or not profiles).
    pub fn load(path: &Path) -> Profiles {
        read_capped(path, MAX_FILE, false)
            .map(|b| Profiles::parse(&b))
            .unwrap_or_default()
    }

    /// Writes them to `path`, readable by the user alone.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        write_private(path, &json, false)
    }

    /// Whether `key` is in any remembered set.
    fn knows(&self, key: &str) -> bool {
        self.sets.values().any(|s| s.heads.contains_key(key))
    }

    /// The scale `key` was last given in any set, if it can be used.
    fn known_scale(&self, key: &str) -> Option<f64> {
        self.sets
            .values()
            .filter_map(|s| s.heads.get(key))
            .map(|c| c.scale)
            .find(|s| usable_scale(*s))
    }

    /// What to do with `heads` (see [`Plan`]).
    pub fn plan(&self, heads: &[Head]) -> Plan {
        let keys = head_keys(heads);
        if let Some(l) = self.remembered(heads, &keys) {
            return Plan::Apply(l);
        }
        let Some(main) = self.default_main(heads, &keys) else {
            return Plan::Apply(Layout::default());
        };
        let default = self.extend_right(heads, &keys, &main);
        match self.unseen_of(&keys, &main).into_iter().next() {
            Some(head) => Plan::AskFirstPlug { head, default },
            None => Plan::Apply(default),
        }
    }

    /// The monitors among `heads` never seen before (by connector name, in
    /// connector order), each to be asked about in turn; none when the set
    /// is remembered.
    pub fn unseen(&self, heads: &[Head]) -> Vec<String> {
        let keys = head_keys(heads);
        if self.remembered(heads, &keys).is_some() {
            return Vec::new();
        }
        match self.default_main(heads, &keys) {
            Some(main) => self.unseen_of(&keys, &main),
            None => Vec::new(),
        }
    }

    fn unseen_of(&self, keys: &[(String, String)], main: &str) -> Vec<String> {
        keys.iter()
            .filter(|(name, key)| name != main && !self.knows(key))
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// The remembered layout of exactly these heads, made safe to apply
    /// (a bad scale becomes the suggested one, one main display among the
    /// screens on).
    fn remembered(&self, heads: &[Head], keys: &[(String, String)]) -> Option<Layout> {
        let set = &self.sets.get(&set_key(heads))?.heads;
        let mut l = Layout::default();
        for (name, key) in keys {
            let head = heads.iter().find(|h| &h.name == name)?;
            let mut config = set.get(key)?.clone();
            if !usable_scale(config.scale) {
                config.scale = head.suggested_scale();
            }
            config.x = config.x.clamp(-MAX_POSITION, MAX_POSITION);
            config.y = config.y.clamp(-MAX_POSITION, MAX_POSITION);
            config.main &= config.enabled;
            if config
                .mirror_of
                .as_ref()
                .is_some_and(|m| m == key || !set.contains_key(m))
            {
                config.mirror_of = None;
            }
            l.heads.push(placed(head, key, config));
        }
        let first_on = l.heads.iter().position(|p| p.config.enabled)?;
        let main = l
            .heads
            .iter()
            .position(|p| p.config.main)
            .unwrap_or(first_on);
        for (i, p) in l.heads.iter_mut().enumerate() {
            p.config.main = i == main;
        }
        Some(l)
    }

    /// The main display for a set never seen: the internal screen, else a
    /// screen seen before, else the first by connector name.
    fn default_main(&self, heads: &[Head], keys: &[(String, String)]) -> Option<String> {
        let internal = keys
            .iter()
            .find(|(name, _)| heads.iter().any(|h| &h.name == name && h.internal));
        let known = keys.iter().find(|(_, key)| self.knows(key));
        internal
            .or(known)
            .or(keys.first())
            .map(|(name, _)| name.clone())
    }

    /// Every head on, the main display at 0,0 and the others to its right
    /// in connector order.
    fn extend_right(&self, heads: &[Head], keys: &[(String, String)], main: &str) -> Layout {
        let mut l = Layout::default();
        for (name, key) in keys {
            let Some(head) = heads.iter().find(|h| &h.name == name) else {
                continue;
            };
            let config = HeadConfig {
                enabled: true,
                x: 0,
                y: 0,
                scale: self
                    .known_scale(key)
                    .unwrap_or_else(|| head.suggested_scale()),
                mode: None,
                main: name == main,
                mirror_of: None,
            };
            l.heads.push(placed(head, key, config));
        }
        let mut row: Vec<String> = vec![main.to_owned()];
        row.extend(keys.iter().map(|(n, _)| n.clone()).filter(|n| n != main));
        l.pack(&row);
        l
    }

    /// Remembers `layout` for the set `heads` make, used now. True when
    /// that changed what is remembered.
    pub fn remember(&mut self, heads: &[Head], layout: &Layout) -> bool {
        self.remember_at(heads, layout, now_secs())
    }

    /// Remembers `layout` for the set `heads` make, used at `now` (seconds
    /// since 1970). Past [`MAX_SETS`] the least recently used other set is
    /// forgotten. True when that changed what is remembered.
    pub fn remember_at(&mut self, heads: &[Head], layout: &Layout, now: u64) -> bool {
        let set = set_key(heads);
        let keys: Vec<String> = head_keys(heads).into_iter().map(|(_, k)| k).collect();
        let configs: BTreeMap<String, HeadConfig> = layout
            .heads
            .iter()
            .filter(|p| keys.contains(&p.key))
            .map(|p| (p.key.clone(), p.config.clone()))
            .collect();
        if configs.len() != keys.len() || !configs.values().any(|c| c.enabled) {
            return false;
        }
        let entry = SetEntry {
            used: now,
            heads: configs,
        };
        if self.sets.get(&set) == Some(&entry) {
            return false;
        }
        self.sets.insert(set.clone(), entry);
        self.forget_beyond_limit(Some(&set));
        true
    }
}

fn usable_scale(s: f64) -> bool {
    s.is_finite() && (MIN_SCALE..=MAX_SCALE).contains(&s)
}

fn placed(head: &Head, key: &str, config: HeadConfig) -> Placed {
    let px = config
        .mode
        .map(|m| (m.width, m.height))
        .or_else(|| head.size())
        .unwrap_or((1920, 1080));
    Placed {
        name: head.name.clone(),
        key: key.to_owned(),
        config,
        px,
    }
}

/// What the host does after the heads changed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Step {
    /// Set the screens up so.
    pub apply: Option<Layout>,
    /// Show the first-plug card for this head.
    pub ask: Option<String>,
    /// Close the card that shows (its monitor went, or another is asked
    /// about).
    pub close_card: bool,
    /// The heads that were connected and are gone (unplugged), by
    /// connector name.
    pub gone: Vec<String>,
}

/// The screens connected now, their layout, the card, the lid and
/// presenting, for the host.
#[derive(Debug)]
pub struct Screens {
    path: PathBuf,
    profiles: Profiles,
    heads: Vec<Head>,
    set: Option<String>,
    /// The layout as remembered (the lid open).
    layout: Option<Layout>,
    /// What the screens are set up as: `layout` with the lid applied.
    applied: Option<Layout>,
    asking: Option<String>,
    /// New monitors waiting for their card, in turn.
    queue: Vec<String>,
    lid_closed: bool,
    /// The screen presented on, while presenting.
    presenting: Option<String>,
    unsaved: bool,
}

impl Screens {
    /// The screens, with the profiles saved at `path`.
    pub fn load(path: impl Into<PathBuf>) -> Screens {
        let path = path.into();
        Screens {
            profiles: Profiles::load(&path),
            path,
            heads: Vec::new(),
            set: None,
            layout: None,
            applied: None,
            asking: None,
            queue: Vec::new(),
            lid_closed: false,
            presenting: None,
            unsaved: false,
        }
    }

    /// The heads connected now (after each change the compositor reports).
    /// A new set is planned; the same set again (a mode or position
    /// changed) needs nothing.
    pub fn heads_changed(&mut self, heads: Vec<Head>) -> Step {
        let key = set_key(&heads);
        if self.set.as_deref() == Some(key.as_str()) {
            self.heads = heads;
            self.refresh_sizes();
            return Step::default();
        }
        let gone: Vec<String> = self
            .heads
            .iter()
            .filter(|old| !heads.iter().any(|h| h.name == old.name))
            .map(|h| h.name.clone())
            .collect();
        self.set = Some(key);
        self.heads = heads;
        let was_asking = self.asking.take();
        let waiting = std::mem::take(&mut self.queue);
        if self.heads.is_empty() {
            self.set_layout(None);
            self.presenting = None;
            return Step {
                close_card: was_asking.is_some(),
                gone,
                ..Step::default()
            };
        }
        let unseen = self.profiles.unseen(&self.heads);
        let (layout, ask) = match self.profiles.plan(&self.heads) {
            Plan::Apply(l) => {
                self.remember(&l);
                (l, None)
            }
            Plan::AskFirstPlug { head, default } => (default, Some(head)),
        };
        // Monitors still waiting for their turn, then the other new ones.
        let connected = |n: &String| self.heads.iter().any(|h| &h.name == n);
        let mut queue: Vec<String> = waiting.into_iter().filter(connected).collect();
        for n in unseen {
            if !queue.contains(&n) {
                queue.push(n);
            }
        }
        queue.retain(|n| Some(n) != ask.as_ref());
        self.queue = queue;
        self.set_layout(Some(layout));
        self.end_stale_presenting();
        let same = was_asking.is_some() && was_asking == ask;
        self.asking = ask.clone();
        Step {
            apply: self.applied.clone(),
            ask: if same { None } else { ask },
            close_card: was_asking.is_some() && !same,
            gone,
        }
    }

    /// Sets the remembered layout and what is applied from it.
    fn set_layout(&mut self, layout: Option<Layout>) {
        self.applied = layout.as_ref().map(|l| with_lid(l, self.lid_closed));
        self.layout = layout;
    }

    /// The sizes the layout places screens by follow the heads' modes.
    fn refresh_sizes(&mut self) {
        let heads = &self.heads;
        for l in [self.layout.as_mut(), self.applied.as_mut()]
            .into_iter()
            .flatten()
        {
            for p in &mut l.heads {
                if p.config.mode.is_none()
                    && let Some(size) = heads.iter().find(|h| h.name == p.name).and_then(Head::size)
                {
                    p.px = size;
                }
            }
        }
    }

    fn remember(&mut self, l: &Layout) {
        if self.profiles.remember(&self.heads, l) && self.profiles.save(&self.path).is_err() {
            self.unsaved = true;
        }
    }

    /// The profiles file was written by another program (Settings): read
    /// it again and, when it holds a layout for the screens connected now,
    /// take it as the layout. The layout to apply comes back (`None`: no
    /// screens). A file that can't be read, isn't profiles, or has no
    /// layout for these screens is refused and nothing changes (the host
    /// logs it). Nothing is written: the file is already what is wanted.
    pub fn reload(&mut self) -> Result<Option<Layout>, &'static str> {
        let bytes = read_capped(&self.path, MAX_FILE, false).ok_or(DISPLAYS_UNREADABLE)?;
        if serde_json::from_slice::<Profiles>(&bytes).is_err() {
            return Err(DISPLAYS_UNREADABLE);
        }
        let profiles = Profiles::parse(&bytes);
        if self.heads.is_empty() {
            self.profiles = profiles;
            return Ok(None);
        }
        let Plan::Apply(layout) = profiles.plan(&self.heads) else {
            return Err(DISPLAYS_NO_LAYOUT);
        };
        if self.layout.is_none() {
            return Err(DISPLAYS_NO_LAYOUT);
        }
        self.profiles = profiles;
        self.set_layout(Some(layout));
        self.end_stale_presenting();
        Ok(self.applied.clone())
    }

    /// True once (then false) when the profiles file couldn't be written.
    pub fn take_unsaved(&mut self) -> bool {
        std::mem::take(&mut self.unsaved)
    }

    /// The main display's connector (as the screens are set up: with the
    /// lid closed, a monitor).
    pub fn main(&self) -> Option<&str> {
        self.applied.as_ref().and_then(Layout::main)
    }

    /// The main display's head.
    pub fn main_head(&self) -> Option<&Head> {
        let main = self.main()?;
        self.heads.iter().find(|h| h.name == main)
    }

    /// The screens as they are set up (the lid applied).
    pub fn layout(&self) -> Option<&Layout> {
        self.applied.as_ref()
    }

    /// The heads connected now.
    pub fn heads(&self) -> &[Head] {
        &self.heads
    }

    /// wl-mirror's argv for each screen that mirrors another now (see
    /// [`mirror_args`]), once the compositor reports both screens on.
    pub fn mirror_commands(&self) -> Vec<Vec<String>> {
        let on: Vec<Head> = self.heads.iter().filter(|h| h.is_on()).cloned().collect();
        self.applied
            .as_ref()
            .map(Layout::mirrors)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(target, source)| mirror_args(&on, &target, &source))
            .collect()
    }

    /// The lid closed (`true`) or opened. The layout to apply when that
    /// changes how the screens are set up.
    pub fn set_lid(&mut self, closed: bool) -> Option<Layout> {
        if self.lid_closed == closed {
            return None;
        }
        self.lid_closed = closed;
        let before = self.applied.clone();
        let layout = self.layout.clone();
        self.set_layout(layout);
        self.end_stale_presenting();
        (self.applied != before)
            .then(|| self.applied.clone())
            .flatten()
    }

    /// The head the first-plug card asks about, until it is answered or
    /// dismissed.
    pub fn asking(&self) -> Option<&str> {
        self.asking.as_deref()
    }

    /// The card closed: the next new monitor waiting for its turn (still
    /// connected and on) is asked about now. `None` while a card is still
    /// asking, or when none is waiting.
    pub fn next_card(&mut self) -> Option<String> {
        if self.asking.is_some() {
            return None;
        }
        while !self.queue.is_empty() {
            let head = self.queue.remove(0);
            let on = self.layout.as_ref().is_some_and(|l| l.enabled(&head));
            if on && self.heads.iter().any(|h| h.name == head) {
                self.asking = Some(head.clone());
                return Some(head);
            }
        }
        None
    }

    /// What a card about `head` shows, while it is connected and on.
    pub fn view(&self, head: &str) -> Option<FirstPlugView> {
        let h = self.heads.iter().find(|h| h.name == head)?;
        let l = self.applied.as_ref()?;
        Some(FirstPlugView {
            head: head.to_owned(),
            label: h.label(),
            side: l.side(head)?,
            main: l.main() == Some(head),
        })
    }

    /// The screen Super+P asks about when no card is up: the first monitor
    /// (not the laptop's own panel) that is connected and on, else any screen
    /// that is on but not the main display. `None` with a single screen.
    pub fn project_target(&self) -> Option<String> {
        if self.heads.len() < 2 {
            return None;
        }
        let l = self.applied.as_ref()?;
        let on = |h: &&Head| l.enabled(&h.name);
        self.heads
            .iter()
            .filter(on)
            .find(|h| !is_internal(&h.name))
            .or_else(|| {
                self.heads
                    .iter()
                    .filter(on)
                    .find(|h| l.main() != Some(h.name.as_str()))
            })
            .map(|h| h.name.clone())
    }

    /// The card asked about now.
    pub fn card(&self) -> Option<FirstPlugView> {
        self.view(self.asking.as_deref()?)
    }

    /// Applies `change` to the layout of the screens connected now and
    /// remembers the result; what to apply (the lid applied) comes back.
    fn change(
        &mut self,
        head: &str,
        change: impl FnOnce(&Layout) -> Option<Layout>,
    ) -> Result<Layout, &'static str> {
        if !self.heads.iter().any(|h| h.name == head) {
            return Err(NOT_CONNECTED);
        }
        let l = self.layout.as_ref().ok_or(NOT_CONNECTED)?;
        let l = change(l).ok_or(CANT_ARRANGE)?;
        self.remember(&l);
        self.set_layout(Some(l));
        self.end_stale_presenting();
        self.applied.clone().ok_or(CANT_ARRANGE)
    }

    /// The first-plug card's answer for `head`; the card is answered.
    pub fn choose(&mut self, head: &str, choice: PlugChoice) -> Result<Layout, &'static str> {
        let l = self.change(head, |l| l.choose(head, choice))?;
        if self.asking.as_deref() == Some(head) {
            self.asking = None;
        }
        Ok(l)
    }

    /// "Make monitor the main display".
    pub fn make_main(&mut self, head: &str) -> Result<Layout, &'static str> {
        self.change(head, |l| l.make_main(head))
    }

    /// "Monitor is on the left/right".
    pub fn set_side(&mut self, head: &str, side: Side) -> Result<Layout, &'static str> {
        self.change(head, |l| l.set_side(head, side))
    }

    /// The card closed without an answer (Esc): the default it showed
    /// stays, and is remembered so it isn't asked again.
    pub fn dismiss(&mut self) {
        if self.asking.take().is_some()
            && let Some(l) = self.layout.clone()
        {
            self.remember(&l);
        }
    }

    /// "Present on {monitor}": `head` extends the desktop (remembered like
    /// the card's Extend) and is presented on until [`Screens::stop_presenting`]
    /// or until it goes.
    pub fn present_on(&mut self, head: &str) -> Result<Layout, &'static str> {
        // Never on the main display as the screens are set up (with the
        // lid closed, a monitor may be).
        if self.main() == Some(head) {
            return Err(CANT_ARRANGE);
        }
        // Checked before anything changes: as it would be set up, the
        // screen may still be off (the lid closed turns the laptop's off)
        // or be the main display. Then the call is refused with nothing set
        // up or remembered, and presenting stays as it was.
        if !self.heads.iter().any(|h| h.name == head) {
            return Err(NOT_CONNECTED);
        }
        let next = self
            .layout
            .as_ref()
            .ok_or(NOT_CONNECTED)?
            .present_on(head)
            .ok_or(CANT_ARRANGE)?;
        let set_up = with_lid(&next, self.lid_closed);
        let presentable = set_up.get(head).is_some_and(|p| {
            p.config.enabled && p.config.mirror_of.is_none() && set_up.main() != Some(head)
        });
        if !presentable {
            return Err(CANT_ARRANGE);
        }
        let l = self.change(head, |_| Some(next))?;
        self.presenting = Some(head.to_owned());
        self.end_stale_presenting();
        if self.presenting.is_none() {
            return Err(CANT_ARRANGE);
        }
        Ok(l)
    }

    pub fn stop_presenting(&mut self) {
        self.presenting = None;
    }

    /// The screen presented on, while presenting.
    pub fn presenting(&self) -> Option<&str> {
        self.presenting.as_deref()
    }

    /// Where the menu bar's "Present" presents (see
    /// [`Layout::present_target`]).
    pub fn present_target(&self, from: Option<&str>) -> Option<String> {
        self.applied.as_ref()?.present_target(from)
    }

    /// Whether the menu bar offers "Present": two screens or more extend
    /// the desktop (or presenting already, to turn it off).
    pub fn can_present(&self) -> bool {
        self.presenting.is_some() || self.applied.as_ref().is_some_and(Layout::extended)
    }

    /// The screens "Present on {monitor}" may name, as (connector, label):
    /// every connected screen but the main display that is on as the
    /// screens are set up (not the laptop's while the lid is closed).
    pub fn present_choices(&self) -> Vec<(String, String)> {
        let (Some(main), Some(applied)) = (self.main(), self.applied.as_ref()) else {
            return Vec::new();
        };
        self.heads
            .iter()
            .filter(|h| h.name != main)
            .filter(|h| applied.get(&h.name).is_some_and(|p| p.config.enabled))
            .map(|h| {
                let name = if h.internal {
                    format!("the {}", h.screen_name())
                } else {
                    h.screen_name()
                };
                (h.name.clone(), name)
            })
            .collect()
    }

    /// Presenting ends when its screen is gone, off, mirroring or main, as
    /// the screens are set up (the lid closed turns the laptop's off).
    fn end_stale_presenting(&mut self) {
        let Some(head) = self.presenting.as_deref() else {
            return;
        };
        let fine = self.applied.as_ref().is_some_and(|l| {
            l.get(head).is_some_and(|p| {
                p.config.enabled && p.config.mirror_of.is_none() && l.main() != Some(head)
            })
        }) && self.heads.iter().any(|h| h.name == head);
        if !fine {
            self.presenting = None;
        }
    }
}
