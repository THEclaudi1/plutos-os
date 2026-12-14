//! Settings' Displays page: the screens plugged in, their arrangement, the
//! main display, resolution and scale.
//!
//! Settings never talks to Wayland. It learns the screens from the shell
//! (`ShellPort::heads`), edits the matching entry of
//! `pikko_shell_core::outputs::Profiles`, writes `~/.config/pikko/displays.json`
//! itself (`Profiles::save`: a temporary file in the same folder, then a
//! rename, readable by the user alone) and tells the shell to read it again
//! (`ShellPort::reapply_displays`). The shell checks the file with `plan()`
//! and applies it; a file it can't use is ignored there.
//!
//! The night light schedule is not here: it is `PrefsSet` of the schedule
//! keys, followed by the shell's own night light timer.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use pikko_app_bridge::{
    DisplayHeadView, DisplayModeView, DisplaysReply, PlugChoice, SettingsEvent,
};
use pikko_shell_core::outputs::{
    CANT_ARRANGE, DISPLAYS_FILE, Head, Layout, MAX_POSITION, Mode, NOT_CONNECTED, Placed, Plan,
    Profiles, suggest_scale,
};
use serde_json::Value;

use super::EventSink;
use crate::ports::ShellPort;

/// How close (in layout units) a dragged screen's edge has to be to another
/// screen's edge for the two to line up. Smaller than the page's keyboard
/// step (10), so an arrow key can always move a screen off an alignment.
pub const SNAP: i64 = 8;
/// The scales a screen can be given, in thousandths: 0.5 to 3.0 in quarters.
pub const MIN_SCALE_MILLI: u32 = 500;
pub const MAX_SCALE_MILLI: u32 = 3000;
pub const SCALE_STEP_MILLI: u32 = 250;
/// The most modes listed for a screen (the biggest first).
const MAX_MODES: usize = 64;

const SAVE_FAILED: &str = "I couldn't save the screen layout.";
const BAD_SCALE: &str = "A screen's size can be 50% to 300%, in steps of 25%.";
const BAD_MODE: &str = "That resolution isn't one this screen can use.";
const FAILED: &str = "I couldn't read the screens.";
const MIRROR_OF_ITSELF: &str = "This is the main display, so it can't show a copy of itself. Choose Mirror on the other screen.";

/// A mode's id on the wire: `<width>x<height>@<refresh in mHz>`.
pub fn mode_id(m: &Mode) -> String {
    format!("{}x{}@{}", m.width, m.height, m.refresh_mhz)
}

/// One rectangle of the arrangement, in layout units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rect {
    x: i64,
    y: i64,
    w: i64,
    h: i64,
}

impl Rect {
    fn of(p: &Placed) -> Rect {
        Rect {
            x: i64::from(p.config.x),
            y: i64::from(p.config.y),
            w: logical(p.px.0, p.config.scale),
            h: logical(p.px.1, p.config.scale),
        }
    }

    fn overlaps(&self, o: &Rect) -> bool {
        self.x < o.x + o.w && o.x < self.x + self.w && self.y < o.y + o.h && o.y < self.y + self.h
    }

    /// Edge to edge, with a stretch of the edge in common.
    fn touches(&self, o: &Rect) -> bool {
        let across_x = self.x < o.x + o.w && o.x < self.x + self.w;
        let across_y = self.y < o.y + o.h && o.y < self.y + self.h;
        ((self.x + self.w == o.x || o.x + o.w == self.x) && across_y)
            || ((self.y + self.h == o.y || o.y + o.h == self.y) && across_x)
    }
}

/// A length in pixels at `scale`, in layout units (at least 1).
fn logical(px: u32, scale: f64) -> i64 {
    ((f64::from(px) / scale).ceil() as i64).clamp(1, i64::from(MAX_POSITION))
}

/// The rectangles of the screens that show their own part of the desktop
/// (on, not mirroring), other than `except`.
fn others(layout: &Layout, except: &str) -> Vec<Rect> {
    layout
        .heads
        .iter()
        .filter(|p| p.name != except && p.config.enabled && p.config.mirror_of.is_none())
        .map(Rect::of)
        .collect()
}

/// No two overlap, and every one can be reached from the others by screens
/// that touch.
fn arrangement_ok(rects: &[Rect]) -> bool {
    for (i, a) in rects.iter().enumerate() {
        if rects[i + 1..].iter().any(|b| a.overlaps(b)) {
            return false;
        }
    }
    let mut seen = vec![false; rects.len()];
    let mut stack = Vec::new();
    if !rects.is_empty() {
        seen[0] = true;
        stack.push(0);
    }
    while let Some(i) = stack.pop() {
        for j in 0..rects.len() {
            if !seen[j] && rects[i].touches(&rects[j]) {
                seen[j] = true;
                stack.push(j);
            }
        }
    }
    seen.into_iter().all(|s| s)
}

/// `v` moved into `[o0 - len + 1, o0 + olen - 1]` (so the two share a
/// stretch of the edge) and lined up with the other's start or end when
/// within [`SNAP`].
fn along(v: i64, o0: i64, olen: i64, len: i64) -> i64 {
    let v = v.clamp(o0 - len + 1, o0 + olen - 1);
    if (v - o0).abs() <= SNAP {
        o0
    } else if ((v + len) - (o0 + olen)).abs() <= SNAP {
        o0 + olen - len
    } else {
        v
    }
}

/// Where `name` goes when dragged to `want`: the spot touching another
/// screen, overlapping none and leaving every screen reachable, that is
/// nearest to where it was dropped. `None` when there is no such spot.
fn snap_position(layout: &Layout, name: &str, want: (i32, i32)) -> Option<(i32, i32)> {
    let me = Rect::of(layout.get(name)?);
    let rest = others(layout, name);
    if rest.is_empty() {
        // The only screen: where it is stays.
        return Some((me.x as i32, me.y as i32));
    }
    let (wx, wy) = (i64::from(want.0), i64::from(want.1));
    let mut best: Option<((i64, i64), i64)> = None;
    for o in &rest {
        let candidates = [
            (o.x + o.w, along(wy, o.y, o.h, me.h)),
            (o.x - me.w, along(wy, o.y, o.h, me.h)),
            (along(wx, o.x, o.w, me.w), o.y + o.h),
            (along(wx, o.x, o.w, me.w), o.y - me.h),
        ];
        for (x, y) in candidates {
            if x.abs() > i64::from(MAX_POSITION) || y.abs() > i64::from(MAX_POSITION) {
                continue;
            }
            let r = Rect { x, y, ..me };
            let mut all = rest.clone();
            all.push(r);
            if !arrangement_ok(&all) {
                continue;
            }
            let d = (x - wx).pow(2) + (y - wy).pow(2);
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some(((x, y), d));
            }
        }
    }
    best.map(|((x, y), _)| (x as i32, y as i32))
}

/// After `name`'s size changed (a mode or a scale): where it is stays when
/// that is still a good arrangement, else it goes to the nearest spot that
/// is, else to the right of the others.
fn refit(layout: &mut Layout, name: &str) {
    let Some(p) = layout.get(name) else { return };
    if !p.config.enabled || p.config.mirror_of.is_some() {
        return;
    }
    let mut all = others(layout, name);
    all.push(Rect::of(p));
    if arrangement_ok(&all) {
        return;
    }
    let (x, y) = (p.config.x, p.config.y);
    let spot = snap_position(layout, name, (x, y)).or_else(|| {
        let rest = others(layout, name);
        let right = rest.iter().max_by_key(|r| r.x + r.w)?;
        let x = (right.x + right.w).min(i64::from(MAX_POSITION));
        Some((x as i32, right.y as i32))
    });
    if let Some((nx, ny)) = spot
        && let Some(p) = layout.heads.iter_mut().find(|p| p.name == name)
    {
        p.config.x = nx;
        p.config.y = ny;
    }
}

/// The layout the screens have now: the remembered one for this set, else
/// the one the shell would set up for it (extended to the right).
fn layout_of(profiles: &Profiles, heads: &[Head]) -> Option<Layout> {
    let layout = match profiles.plan(heads) {
        Plan::Apply(l) => l,
        Plan::AskFirstPlug { default, .. } => default,
    };
    (!layout.heads.is_empty()).then_some(layout)
}

fn head_view(p: &Placed, head: &Head, main: Option<&str>) -> DisplayHeadView {
    let current = p
        .config
        .mode
        .as_ref()
        .map(mode_id)
        .or_else(|| head.modes.iter().find(|m| m.current).map(mode_id))
        .or_else(|| head.modes.iter().find(|m| m.preferred).map(mode_id))
        .unwrap_or_default();
    let mut modes: Vec<DisplayModeView> = Vec::new();
    for m in &head.modes {
        let id = mode_id(m);
        if modes.iter().any(|v| v.id == id) {
            continue;
        }
        modes.push(DisplayModeView {
            current: id == current,
            id,
            width: m.width,
            height: m.height,
            refresh_mhz: m.refresh_mhz,
            preferred: m.preferred,
        });
    }
    modes.sort_by(|a, b| {
        (u64::from(b.width) * u64::from(b.height), b.refresh_mhz)
            .cmp(&(u64::from(a.width) * u64::from(a.height), a.refresh_mhz))
    });
    modes.truncate(MAX_MODES);
    let r = Rect::of(p);
    DisplayHeadView {
        name: p.name.clone(),
        label: head.label(),
        internal: head.internal,
        enabled: p.config.enabled,
        main: main == Some(p.name.as_str()),
        mirroring: p.config.mirror_of.is_some(),
        x: p.config.x,
        y: p.config.y,
        width: r.w as u32,
        height: r.h as u32,
        scale_milli: (p.config.scale * 1000.0).round() as u32,
        suggested_scale_milli: (suggest_scale(p.px.0, head.phys_mm.0) * 1000.0).round() as u32,
        mode_id: current,
        modes,
    }
}

/// What the page shows for `layout` on `heads`.
pub fn reply(layout: &Layout, heads: &[Head]) -> DisplaysReply {
    let main = layout.main().map(str::to_owned);
    let views: Vec<DisplayHeadView> = layout
        .heads
        .iter()
        .filter_map(|p| {
            let head = heads.iter().find(|h| h.name == p.name)?;
            Some(head_view(p, head, main.as_deref()))
        })
        .collect();
    let on = views.iter().filter(|v| v.enabled && !v.mirroring).count();
    DisplaysReply {
        heads: views,
        main,
        arrangeable: on >= 2,
    }
}

pub struct Displays {
    shell: Rc<dyn ShellPort>,
    path: PathBuf,
    sink: RefCell<Option<Rc<dyn EventSink>>>,
}

impl Displays {
    /// The screens' layouts live at `path` (production: `displays_file()`).
    pub fn new(shell: Rc<dyn ShellPort>, path: PathBuf) -> Displays {
        Displays {
            shell,
            path,
            sink: RefCell::new(None),
        }
    }

    pub fn set_sink(&self, sink: Rc<dyn EventSink>) {
        *self.sink.borrow_mut() = Some(sink);
    }

    fn emit(&self, r: &DisplaysReply) {
        let e = SettingsEvent::Displays {
            heads: r.heads.clone(),
            main: r.main.clone(),
        };
        if let (Ok(json), Some(s)) = (serde_json::to_string(&e), self.sink.borrow().clone()) {
            s.emit("displays", &json);
        }
    }

    fn value(r: &DisplaysReply) -> Result<Value, String> {
        serde_json::to_value(r).map_err(|_| FAILED.to_string())
    }

    fn state(&self) -> Result<(Vec<Head>, Profiles, Layout), String> {
        let heads = self.shell.heads()?;
        let profiles = Profiles::load(&self.path);
        let layout = layout_of(&profiles, &heads).ok_or_else(|| NOT_CONNECTED.to_string())?;
        Ok((heads, profiles, layout))
    }

    /// `DisplaysList`.
    pub fn list(&self) -> Result<Value, String> {
        let (heads, _, layout) = self.state()?;
        Self::value(&reply(&layout, &heads))
    }

    /// One change to `head`'s part of the layout: checked against the
    /// screens plugged in now, written to the file, and the shell told.
    fn edit(
        &self,
        head: &str,
        change: impl FnOnce(&mut Layout, &Head) -> Result<(), String>,
    ) -> Result<Value, String> {
        let (heads, mut profiles, layout) = self.state()?;
        let h = heads
            .iter()
            .find(|h| h.name == head)
            .ok_or_else(|| NOT_CONNECTED.to_string())?;
        let mut new = layout.clone();
        change(&mut new, h)?;
        profiles.remember(&heads, &new);
        profiles
            .save(&self.path)
            .map_err(|_| SAVE_FAILED.to_string())?;
        self.shell.reapply_displays()?;
        let r = reply(&new, &heads);
        self.emit(&r);
        Self::value(&r)
    }

    /// `DisplaysSetLayout`: where a dragged screen was dropped.
    pub fn set_layout(&self, head: &str, x: i32, y: i32) -> Result<Value, String> {
        self.edit(head, |l, _| {
            let p = l.get(head).ok_or_else(|| NOT_CONNECTED.to_string())?;
            if !p.config.enabled || p.config.mirror_of.is_some() {
                return Err(CANT_ARRANGE.to_string());
            }
            let (nx, ny) =
                snap_position(l, head, (x, y)).ok_or_else(|| CANT_ARRANGE.to_string())?;
            if let Some(p) = l.heads.iter_mut().find(|p| p.name == head) {
                p.config.x = nx;
                p.config.y = ny;
            }
            Ok(())
        })
    }

    /// `DisplaysMakeMain`: the main display flag moves to this one screen.
    pub fn make_main(&self, head: &str) -> Result<Value, String> {
        self.edit(head, |l, _| {
            *l = l.make_main(head).ok_or_else(|| CANT_ARRANGE.to_string())?;
            Ok(())
        })
    }

    /// `DisplaysSetMode`: one of the modes the screen lists.
    pub fn set_mode(&self, head: &str, id: &str) -> Result<Value, String> {
        self.edit(head, |l, h| {
            let m = h
                .modes
                .iter()
                .find(|m| mode_id(m) == id)
                .ok_or_else(|| BAD_MODE.to_string())?;
            let p = l
                .heads
                .iter_mut()
                .find(|p| p.name == head)
                .ok_or_else(|| NOT_CONNECTED.to_string())?;
            p.config.mode = Some(Mode {
                width: m.width,
                height: m.height,
                refresh_mhz: m.refresh_mhz,
                preferred: false,
                current: false,
            });
            p.px = (m.width, m.height);
            refit(l, head);
            Ok(())
        })
    }

    /// `DisplaysSetScale`: 0.5 to 3.0 in quarters, as thousandths.
    pub fn set_scale(&self, head: &str, milli: u32) -> Result<Value, String> {
        if !(MIN_SCALE_MILLI..=MAX_SCALE_MILLI).contains(&milli)
            || !milli.is_multiple_of(SCALE_STEP_MILLI)
        {
            return Err(BAD_SCALE.to_string());
        }
        self.edit(head, |l, _| {
            let p = l
                .heads
                .iter_mut()
                .find(|p| p.name == head)
                .ok_or_else(|| NOT_CONNECTED.to_string())?;
            p.config.scale = f64::from(milli) / 1000.0;
            refit(l, head);
            Ok(())
        })
    }
}

impl Displays {
    /// `DisplaysSetUse`: Extend, Mirror (a copy of the main display, shown by the shell's
    /// wl-mirror) or Use only this screen, at any time: the same change as the first-plug
    /// card's answer, remembered for this set of screens.
    pub fn set_use(&self, head: &str, choice: PlugChoice) -> Result<Value, String> {
        self.edit(head, |l, _| {
            if choice == PlugChoice::Mirror && l.main() == Some(head) {
                return Err(MIRROR_OF_ITSELF.to_string());
            }
            *l = l
                .choose(head, choice)
                .ok_or_else(|| CANT_ARRANGE.to_string())?;
            // A screen that stops mirroring still has the main display's corner: it moves
            // beside the others.
            refit(l, head);
            Ok(())
        })
    }
}

/// `~/.config/pikko/displays.json`, where the shell reads it too.
pub fn displays_file() -> PathBuf {
    gio::glib::user_config_dir().join(DISPLAYS_FILE)
}
