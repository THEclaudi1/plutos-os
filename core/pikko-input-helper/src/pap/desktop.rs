//! The merged desktop tree (Task 4): every window the read covers, as one
//! PAP tree for agentd, and the trees the helper sent lately.
//!
//! The tree:
//! - The root is a `Desktop` node with key `desktop` and the screens'
//!   bounds. Its children are the protected Plutos surfaces (role `Pane`,
//!   named "Plutos", no actions, in front), then the windows, front to back.
//! - A window node's key is `window.<app_id>` and its bounds are the
//!   compositor's rectangle in screen points. Every node under it has screen
//!   bounds too (the window's origin is added to the bridge's).
//! - A window hidden whole is one window node with `HIDDEN`, no children,
//!   and today's name: `""` for never-show (and then no key either, so not
//!   even its app id is sent), else `UNANSWERED_NAME`. Its title never
//!   leaves the helper (F9).
//! - While a system prompt is open, the root has one child: a window node
//!   named "A system prompt is open", `HIDDEN`, with no children. Nothing
//!   is read.
//!
//! The helper keeps the last [`KEEP_MIRRORS`] trees it sent, keyed by the
//! seq of their last frame, so a `PapRead` from any of them gets a diff
//! (`serve`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

use pap_tree::{Mirror, Node, NodeValue, RectI, Refs, Role, Shape, States};
use pikko_agent::computer::pap::PapScope;
use pikko_agent::computer::{Element, ElementId, NeverShow, Rect};

use super::bridge::{
    BridgeCtx, BridgeRead, Caps, Hidden, RESERVED_STRING_BYTES, RESERVED_STRINGS, bridge_windows,
    label, rect_i,
};
use super::ids::{IdAlloc, KEEP_READS, SourceKey};
use crate::pikko::atspi::{AtspiRead, AtspiTree};
use crate::pikko::windows::CompWindow;

/// How many sent trees are kept for diffs (the ids of the same reads are
/// kept too, `ids::KEEP_READS`).
pub const KEEP_MIRRORS: usize = KEEP_READS as usize;
/// Kept trees cost at most about this much memory, the newest one aside:
/// older ones are dropped first, and a `since` naming one gets a snapshot.
pub const KEPT_BYTES: usize = 96 * 1024 * 1024;

pub const DESKTOP_KEY: &str = "desktop";
pub const SYSTEM_PROMPT_NAME: &str = "A system prompt is open";
pub const PROTECTED_NAME: &str = "Plutos";
const WINDOW_KEY: &str = "window.";

/// What a mirror node costs in memory: about `pap_tree`'s own estimate.
const NODE_COST: usize = 320 + 8;

/// What one read sees besides the accessibility tree.
pub struct View<'a> {
    /// The compositor's windows (any order; minimised ones are left out).
    pub windows: &'a [CompWindow],
    pub screens: &'a [Rect],
    pub never_show: &'a NeverShow,
    /// The app id a process's systemd or Snap scope names.
    pub scope_of: &'a dyn Fn(i32) -> Option<String>,
    /// The shell's guard: a system prompt is open.
    pub system_prompt: bool,
    /// The shell's guard: Plutos's own surfaces, in screen points.
    pub protected: &'a [Rect],
}

/// One read's tree, before it is sent.
pub struct Built {
    pub mirror: Mirror,
    /// Windows hidden whole because they weren't read completely (or the
    /// response was full). Counted for the log (Task 8), never named.
    pub hidden_unread: usize,
    /// The walker's budget (nodes or time) ran out during the read.
    pub budget_spent: bool,
}

struct Kept {
    seq: u64,
    mirror: Mirror,
    bytes: usize,
}

/// The helper's desktop: node ids for the session, the trees it sent, and
/// the next frame seq.
pub struct Desktop {
    ids: IdAlloc,
    kept: VecDeque<Kept>,
    next_seq: u64,
    caps: Caps,
}

impl Default for Desktop {
    fn default() -> Self {
        Desktop::new()
    }
}

impl Desktop {
    /// Frame seqs start at a random value each time the helper starts, so an
    /// agentd mirror left from a helper that was restarted never names a seq
    /// this one sent (it would get a diff against the wrong tree).
    pub fn new() -> Desktop {
        Desktop::starting_at(boot_seq())
    }

    /// Frame seqs start at `seq` (tests).
    pub fn starting_at(seq: u64) -> Desktop {
        Desktop {
            ids: IdAlloc::new(),
            kept: VecDeque::new(),
            next_seq: seq.max(1),
            caps: Caps::desktop(),
        }
    }

    /// The element a PAP ref names now (see `ref_element_seen`): the
    /// desktop is read again (All scope), so a window that moved since the
    /// last answer is clicked where it is. A key is resolved in the tree
    /// kept under `pap_seq`, the one the model saw; with no seq, or one no
    /// longer kept, it must be unique on the whole desktop. The newest tree
    /// answered is never assumed: another reader (`pikko pap dump`, or a
    /// read after focus moved) may have been answered since.
    pub fn ref_now<R: AtspiRead>(
        &mut self,
        tree: Option<&mut AtspiTree<R>>,
        view: &View,
        r: &str,
        pap_seq: Option<u64>,
    ) -> Option<Element> {
        let now = self
            .build(tree, view, &PapScope::All, &Shape::default())
            .mirror;
        let seen = pap_seq.and_then(|seq| self.kept(seq));
        ref_element_seen(&now, seen, r)
    }

    /// Node ids start at `first` (tests; they start at a random value
    /// otherwise, see `IdAlloc::new`).
    pub fn ids_from(self, first: u64) -> Desktop {
        Desktop {
            ids: IdAlloc::starting_at(first),
            ..self
        }
    }

    pub fn with_caps(self, caps: Caps) -> Desktop {
        Desktop { caps, ..self }
    }

    /// Reads the windows `scope` covers into one desktop tree (see the
    /// module docs). `tree` is None when the accessibility bus can't be
    /// reached: every window is then hidden whole.
    ///
    /// In `Focused` scope every on-screen window of the focused window's app
    /// is read (two windows the accessibility tree can't tell apart are
    /// both hidden), and only the focused one is kept. No other app is
    /// asked anything.
    pub fn build<R: AtspiRead>(
        &mut self,
        tree: Option<&mut AtspiTree<R>>,
        view: &View,
        scope: &PapScope,
        shape: &Shape,
    ) -> Built {
        let root = self.ids.id_for(SourceKey::Desktop);
        let screen = union(view.screens);
        let mut top = Node {
            key: Some(DESKTOP_KEY.into()),
            bounds: screen,
            ..Node::new(root, Role::Desktop)
        };
        let mut nodes: Vec<Node> = Vec::new();
        let mut focus = None;
        let mut out = Built {
            mirror: Mirror::new(),
            hidden_unread: 0,
            budget_spent: false,
        };
        if view.system_prompt {
            let id = self.ids.id_for(SourceKey::SystemPrompt);
            top.children.push(id);
            nodes.push(Node {
                name: SYSTEM_PROMPT_NAME.into(),
                states: States::HIDDEN,
                bounds: screen,
                ..Node::new(id, Role::Window)
            });
            focus = Some(id);
        } else {
            for (index, r) in view.protected.iter().enumerate() {
                let id = self.ids.id_for(SourceKey::Protected { index });
                top.children.push(id);
                nodes.push(Node {
                    name: PROTECTED_NAME.into(),
                    bounds: rect_i(*r),
                    ..Node::new(id, Role::Pane)
                });
            }
            let on_screen = front_to_back(view.windows);
            let chosen = choose(&on_screen, scope);
            // Window ids first, front to back, so they are small and stay put.
            for w in &chosen {
                self.ids.id_for(SourceKey::Window { id: w.id });
            }
            let to_read = to_read(&on_screen, &chosen, scope);
            let mut cx = BridgeCtx::new(view.never_show, view.screens).with_caps(self.caps.clone());
            let mut answers: HashMap<u32, BridgeRead> = if to_read.is_empty() {
                HashMap::new()
            } else {
                bridge_windows(tree, &to_read, view.scope_of, &mut self.ids, &mut cx)
                    .into_iter()
                    .collect()
            };
            out.budget_spent = cx.budget.nodes_left == 0
                || cx.budget.deadline.is_some_and(|d| Instant::now() >= d);
            let mut keys = OwnStrings::default();
            for w in chosen {
                let answer = answers.remove(&w.id).unwrap_or(BridgeRead::HiddenWhole {
                    reason: Hidden::Unread,
                });
                let mut theirs = match answer {
                    BridgeRead::Read(read, _) => {
                        window_nodes(read, w, shape, keys.window_key(&w.app_id))
                    }
                    BridgeRead::HiddenWhole { reason } => {
                        if reason == Hidden::Unread {
                            out.hidden_unread += 1;
                        }
                        let key = match reason {
                            Hidden::NeverShow => None,
                            Hidden::Unmatched | Hidden::Unread => keys.window_key(&w.app_id),
                        };
                        vec![Node {
                            key,
                            name: reason.name().into(),
                            states: States::HIDDEN,
                            bounds: rect_i(w.rect),
                            ..Node::new(
                                self.ids.id_for(SourceKey::Window { id: w.id }),
                                Role::Window,
                            )
                        }]
                    }
                };
                let window = theirs[0].id;
                if w.focused() && focus.is_none() {
                    let inside = theirs
                        .iter()
                        .skip(1)
                        .find(|n| n.states.contains(States::FOCUSED));
                    focus = Some(inside.map_or(window, |n| n.id));
                }
                top.children.push(window);
                nodes.append(&mut theirs);
            }
        }
        self.ids.end_read();
        nodes.insert(0, top);
        out.mirror = Mirror::from_tree(0, root, nodes, focus);
        out
    }

    /// The tree sent with `seq` as its last frame's seq, if still kept.
    pub fn kept(&self, seq: u64) -> Option<&Mirror> {
        self.kept.iter().find(|k| k.seq == seq).map(|k| &k.mirror)
    }

    /// The seqs of the kept trees, oldest first.
    pub fn kept_seqs(&self) -> Vec<u64> {
        self.kept.iter().map(|k| k.seq).collect()
    }

    /// Takes `n` frame seqs; returns the first.
    pub fn take_seqs(&mut self, n: usize) -> u64 {
        let first = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(n as u64).max(1);
        first
    }

    /// Keeps `mirror`, sent with `seq` as its last frame's seq. At most
    /// [`KEEP_MIRRORS`] trees and [`KEPT_BYTES`] are kept, the newest always.
    pub fn keep(&mut self, seq: u64, mirror: Mirror) {
        let bytes = cost(&mirror);
        self.kept.push_back(Kept { seq, mirror, bytes });
        while self.kept.len() > KEEP_MIRRORS {
            self.kept.pop_front();
        }
        while self.kept.len() > 1 && self.kept.iter().map(|k| k.bytes).sum::<usize>() > KEPT_BYTES {
            self.kept.pop_front();
        }
    }
}

/// A seq to start at, different each time the helper starts.
fn boot_seq() -> u64 {
    // Room to count up for ever; never 0.
    (super::ids::boot_random() >> 16) + 1
}

/// The windows on screen, front to back.
fn front_to_back(windows: &[CompWindow]) -> Vec<CompWindow> {
    let mut on: Vec<CompWindow> = windows.iter().filter(|w| !w.minimised()).cloned().collect();
    on.sort_by_key(|w| w.stacking);
    on
}

/// The windows the tree shows, front to back.
fn choose<'a>(on_screen: &'a [CompWindow], scope: &PapScope) -> Vec<&'a CompWindow> {
    match scope {
        PapScope::All => on_screen.iter().collect(),
        PapScope::App(id) => on_screen.iter().filter(|w| w.app_id == *id).collect(),
        PapScope::Focused => on_screen
            .iter()
            .find(|w| w.focused())
            .or(on_screen.first())
            .into_iter()
            .collect(),
    }
}

/// The windows the bridge reads: the chosen ones, plus, in `Focused` scope,
/// the other windows of the focused window's app.
fn to_read(on_screen: &[CompWindow], chosen: &[&CompWindow], scope: &PapScope) -> Vec<CompWindow> {
    match (scope, chosen.first()) {
        (PapScope::Focused, Some(f)) => on_screen
            .iter()
            .filter(|w| {
                w.id == f.id || w.pid == f.pid || (!w.app_id.is_empty() && w.app_id == f.app_id)
            })
            .cloned()
            .collect(),
        _ => chosen.iter().map(|w| (*w).clone()).collect(),
    }
}

/// One read window's nodes for the desktop tree: screen bounds, the window
/// key, no `HIDDEN` (only the helper sets it, and only on a window hidden
/// whole), and with `viewport_only`, no offscreen node.
fn window_nodes(
    mut read: Vec<Node>,
    w: &CompWindow,
    shape: &Shape,
    key: Option<String>,
) -> Vec<Node> {
    let (ox, oy) = origin(&w.rect);
    for n in &mut read {
        n.states.remove(States::HIDDEN);
        if let Some(b) = &mut n.bounds {
            b.x = b.x.saturating_add(ox);
            b.y = b.y.saturating_add(oy);
        }
    }
    let window = &mut read[0];
    window.key = key;
    window.bounds = rect_i(w.rect);
    if shape.viewport_only {
        read = drop_offscreen(read);
    }
    read
}

/// Leaves out offscreen nodes (the window node aside) and everything under
/// them. A node that lost a child says how many it has (`row_count`), as a
/// cut does. `read` is in breadth-first order, the window node first.
fn drop_offscreen(read: Vec<Node>) -> Vec<Node> {
    let mut gone: HashSet<u64> = HashSet::new();
    for (i, n) in read.iter().enumerate() {
        if i > 0 && n.states.contains(States::OFFSCREEN) {
            gone.insert(n.id);
        }
        if gone.contains(&n.id) {
            gone.extend(n.children.iter().copied());
        }
    }
    read.into_iter()
        .filter(|n| !gone.contains(&n.id))
        .map(|mut n| {
            if n.children.iter().any(|c| gone.contains(c)) {
                if n.row_count.is_none() {
                    n.row_count = Some(u32::try_from(n.children.len()).unwrap_or(u32::MAX));
                }
                n.children.retain(|c| !gone.contains(c));
            }
            n
        })
        .collect()
}

/// A window's origin in whole points.
fn origin(r: &Rect) -> (i32, i32) {
    rect_i(*r).map_or((0, 0), |b| (b.x, b.y))
}

/// The smallest rectangle holding every screen.
fn union(screens: &[Rect]) -> Option<RectI> {
    let first = screens.first()?;
    let (mut l, mut t) = (first.x, first.y);
    let (mut r, mut b) = (first.x + first.width, first.y + first.height);
    for s in screens {
        l = l.min(s.x);
        t = t.min(s.y);
        r = r.max(s.x + s.width);
        b = b.max(s.y + s.height);
    }
    rect_i(Rect {
        x: l,
        y: t,
        width: r - l,
        height: b - t,
    })
}

/// The strings the desktop adds beside what the bridge read: the window
/// keys. The bridge leaves `RESERVED_STRINGS` and `RESERVED_STRING_BYTES`
/// for them; a key that won't fit is left off (a window may have none).
#[derive(Default)]
struct OwnStrings {
    keys: HashSet<String>,
    bytes: usize,
}

/// Room kept inside the reserve for the desktop's fixed names.
const FIXED_STRINGS: usize = 8;
const FIXED_STRING_BYTES: usize = 1024;

impl OwnStrings {
    fn window_key(&mut self, app_id: &str) -> Option<String> {
        if app_id.is_empty() {
            return None;
        }
        let key = label(&format!("{WINDOW_KEY}{app_id}"));
        if self.keys.contains(&key) {
            return Some(key);
        }
        if self.keys.len() + 1 > RESERVED_STRINGS - FIXED_STRINGS
            || self.bytes + key.len() > RESERVED_STRING_BYTES - FIXED_STRING_BYTES
        {
            return None;
        }
        self.bytes += key.len();
        self.keys.insert(key.clone());
        Some(key)
    }
}

/// About what a tree costs to keep.
fn cost(m: &Mirror) -> usize {
    m.iter()
        .map(|n| {
            NODE_COST
                + n.name.len()
                + n.description.len()
                + n.key.as_ref().map_or(0, String::len)
                + n.role_raw.as_ref().map_or(0, String::len)
                + match &n.value {
                    Some(NodeValue::Text(t)) => t.len(),
                    _ => 0,
                }
                + 4 * n.actions.len()
                + 8 * n.children.len()
        })
        .sum()
}

/// True when every string `m` uses fits one fd 3 answer's string table
/// (at most `MAX_STRINGS` strings and `MAX_STRING_TABLE_BYTES`), so none is
/// sent as "no string". The bridge's caps and the desktop's reserve keep it
/// so; `serve` checks it on every answer.
pub fn strings_fit(m: &Mirror) -> bool {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut bytes = 0usize;
    let strings = m
        .iter()
        .flat_map(|n| {
            [
                Some(n.name.as_str()),
                Some(n.description.as_str()),
                n.key.as_deref(),
                n.role_raw.as_deref(),
            ]
        })
        .flatten()
        .chain(m.actions().iter().map(|a| a.label.as_str()));
    for s in strings {
        let s = cut(s, pap_schema::MAX_STRING_BYTES);
        if !s.is_empty() && seen.insert(s) {
            bytes += s.len();
        }
    }
    seen.len() <= pap_schema::MAX_STRINGS && bytes <= pap_schema::MAX_STRING_TABLE_BYTES
}

fn cut(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn centre_inside(b: RectI, outer: RectI) -> bool {
    let (cx, cy) = (
        f64::from(b.x) + f64::from(b.w) / 2.0,
        f64::from(b.y) + f64::from(b.h) / 2.0,
    );
    let (x, y) = (f64::from(outer.x), f64::from(outer.y));
    cx >= x && cy >= y && cx <= x + f64::from(outer.w) && cy <= y + f64::from(outer.h)
}

/// A PAP ref (`#45`, `[#45]`, a key unique in the tree such as `save` or
/// `[save]`) in a desktop tree, as the element `perform` checks and clicks
/// (F1): its screen bounds, and the app and title of the window it is in.
///
/// It is `secure` (so `refuse_hidden_target` refuses it) when it or
/// anything above it is secure or hidden, when it is a protected Plutos
/// pane, and for the desktop root. A hidden window carries no title. None
/// for a ref the tree doesn't have, a node with no bounds, and one that is
/// offscreen or whose centre is outside its window.
pub fn ref_element(m: &Mirror, r: &str) -> Option<Element> {
    ref_element_seen(m, None, r)
}

/// As `ref_element`, where the model looked: a key (`save`, `[save]`) is
/// resolved in `seen`, the tree the model saw (unique in that tree, which
/// may be one window's), and an id (`#45`) desktop-wide.
/// Either way the node is then looked up in `now`, the desktop as it is,
/// for its bounds and every check. With no `seen`, a key must be unique in
/// `now`.
pub fn ref_element_seen(now: &Mirror, seen: Option<&Mirror>, r: &str) -> Option<Element> {
    let id = match (id_ref(r), seen) {
        (Some(id), _) => id,
        (None, Some(seen)) => Refs::new(seen).resolve(r)?,
        (None, None) => Refs::new(now).resolve(r)?,
    };
    element_at(now, id, r)
}

/// The id an id ref (`#45`, `[#45]`, `45`) names; None for a key.
fn id_ref(r: &str) -> Option<u64> {
    let s = r.trim();
    let s = s
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(s);
    let digits = s.strip_prefix('#').unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // Too long for a u64: no node has it.
    Some(digits.parse().unwrap_or(0))
}

fn element_at(m: &Mirror, id: u64, r: &str) -> Option<Element> {
    let n = m.node(id)?;
    let b = n.bounds?;
    let mut parent: HashMap<u64, u64> = HashMap::new();
    for p in m.iter() {
        for c in &p.children {
            parent.insert(*c, p.id);
        }
    }
    // The path up to the root's child: the window (or pane) it is in.
    let mut path = vec![n];
    let mut at = id;
    while let Some(&p) = parent.get(&at) {
        if p == m.root_id() {
            break;
        }
        path.push(m.node(p)?);
        at = p;
    }
    let top = *path.last()?;
    let hidden = path
        .iter()
        .any(|x| x.is_secure() || x.states.intersects(States::SECURE | States::HIDDEN));
    let secure = hidden || id == m.root_id() || top.role == Role::Pane;
    // A node scrolled out of its window, or whose centre is outside it, is
    // not where a click at its centre would land: it isn't on screen.
    if !secure && (n.states.contains(States::OFFSCREEN) || !centre_inside(b, top.bounds?)) {
        return None;
    }
    let app = top
        .key
        .as_deref()
        .and_then(|k| k.strip_prefix(WINDOW_KEY))
        .unwrap_or("");
    let title = if top.states.contains(States::HIDDEN) {
        ""
    } else {
        top.name.as_str()
    };
    Some(Element {
        id: ElementId(r.trim().to_string()),
        role: pap_tree::role_name(n.role, n.role_raw.as_deref()).to_string(),
        name: n.name.clone(),
        frame: Rect {
            x: f64::from(b.x),
            y: f64::from(b.y),
            width: f64::from(b.w),
            height: f64::from(b.h),
        },
        secure,
        enabled: n.states.contains(States::ENABLED),
        app_bundle: app.to_string(),
        window_title: title.to_string(),
        default_button: false,
        default_button_unknown: false,
    })
}
