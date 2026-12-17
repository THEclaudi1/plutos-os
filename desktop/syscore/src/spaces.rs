//! Shell-owned spaces: named sets of windows kept in memory for one session.
//! Going to a space minimises the windows of the others and brings this
//! one's back; nothing is closed and no window is ever lost.
use std::collections::{HashMap, HashSet};

use pikko_ipc::{WindowBrief, WindowGroup};

use crate::text::clean_label;

const NAME_MAX: usize = 24;
const FIRST_SPACE: &str = "This desktop";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SpaceId(pub u32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceView {
    pub id: SpaceId,
    pub name: String,
    pub windows: Vec<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceAction {
    Unminimise(u64),
    Activate(u64),
    Minimise(u64),
}

/// What `suggest` made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub spaces: Vec<SpaceView>,
}

/// Applies actions to the compositor (production: `WlCommand`).
pub trait SpaceBackend {
    fn apply(&self, a: &[SpaceAction]);
}

#[derive(Debug, Clone)]
struct Space {
    id: SpaceId,
    name: String,
    windows: Vec<u64>,
}

#[derive(Debug, Clone)]
struct Snapshot {
    spaces: Vec<Space>,
    current: SpaceId,
}

#[derive(Debug)]
pub struct Spaces {
    spaces: Vec<Space>,
    current: SpaceId,
    next_id: u32,
    /// Every open window and its app.
    known: HashMap<u64, String>,
    before_suggestion: Option<Snapshot>,
}

impl Default for Spaces {
    fn default() -> Self {
        Self::new()
    }
}

impl Spaces {
    pub fn new() -> Self {
        let id = SpaceId(1);
        Spaces {
            spaces: vec![Space {
                id,
                name: FIRST_SPACE.into(),
                windows: Vec::new(),
            }],
            current: id,
            next_id: 2,
            known: HashMap::new(),
            before_suggestion: None,
        }
    }

    fn fresh_id(&mut self) -> SpaceId {
        let id = SpaceId(self.next_id);
        self.next_id += 1;
        id
    }

    /// A new window joins the current space. Seen again: no change.
    pub fn on_window(&mut self, w: u64, app: &str) {
        if self.known.contains_key(&w) {
            return;
        }
        self.known.insert(w, clean_label(app, NAME_MAX));
        let cur = self.current;
        if let Some(s) = self.spaces.iter_mut().find(|s| s.id == cur) {
            s.windows.push(w);
        }
    }

    pub fn on_closed(&mut self, w: u64) {
        self.known.remove(&w);
        for s in &mut self.spaces {
            s.windows.retain(|x| *x != w);
        }
    }

    pub fn current(&self) -> SpaceId {
        self.current
    }

    pub fn list(&self) -> Vec<SpaceView> {
        self.spaces
            .iter()
            .map(|s| SpaceView {
                id: s.id,
                name: s.name.clone(),
                windows: s.windows.clone(),
            })
            .collect()
    }

    /// Moves a known window to another existing space. Anything else: no change.
    pub fn move_window(&mut self, w: u64, to: SpaceId) {
        if !self.known.contains_key(&w) || !self.spaces.iter().any(|s| s.id == to) {
            return;
        }
        for s in &mut self.spaces {
            s.windows.retain(|x| *x != w);
        }
        if let Some(s) = self.spaces.iter_mut().find(|s| s.id == to) {
            s.windows.push(w);
        }
    }

    pub fn rename(&mut self, id: SpaceId, name: &str) {
        let cleaned = clean_label(name, NAME_MAX);
        let cleaned = cleaned.trim();
        if cleaned.is_empty() {
            return;
        }
        if let Some(s) = self.spaces.iter_mut().find(|s| s.id == id) {
            s.name = cleaned.to_string();
        }
    }

    /// Makes one space per group. Only windows this session knows are used,
    /// each at most once; ids a group names that are unknown or already
    /// placed are ignored, and windows no group names stay together in
    /// "This desktop". Nothing moves on screen until `go`.
    pub fn suggest(&mut self, groups: Vec<WindowGroup>) -> Suggestion {
        self.before_suggestion = Some(Snapshot {
            spaces: self.spaces.clone(),
            current: self.current,
        });
        let old_current_first: Option<u64> = self
            .spaces
            .iter()
            .find(|s| s.id == self.current)
            .and_then(|s| s.windows.first().copied());
        let mut placed: HashSet<u64> = HashSet::new();
        let mut spaces: Vec<Space> = Vec::new();
        for g in groups {
            let ids: Vec<u64> = g
                .ids
                .into_iter()
                .filter(|w| self.known.contains_key(w) && placed.insert(*w))
                .collect();
            if ids.is_empty() {
                continue;
            }
            let name = clean_label(&g.name, NAME_MAX);
            let name = name.trim();
            let name = if name.is_empty() {
                format!("Group {}", spaces.len() + 1)
            } else {
                name.to_string()
            };
            let id = self.fresh_id();
            spaces.push(Space {
                id,
                name,
                windows: ids,
            });
        }
        // Keep the original order of leftovers.
        let mut rest: Vec<u64> = Vec::new();
        for s in &self.spaces {
            for w in &s.windows {
                if !placed.contains(w) {
                    rest.push(*w);
                }
            }
        }
        if !rest.is_empty() || spaces.is_empty() {
            let id = self.fresh_id();
            spaces.push(Space {
                id,
                name: FIRST_SPACE.into(),
                windows: rest,
            });
        }
        let current = old_current_first
            .and_then(|w| spaces.iter().find(|s| s.windows.contains(&w)))
            .unwrap_or(&spaces[0])
            .id;
        self.spaces = spaces;
        self.current = current;
        Suggestion {
            spaces: self.list(),
        }
    }

    /// Puts the spaces back as they were before the last `suggest`. Windows
    /// closed since are dropped; windows opened since join the current space.
    /// False when there is nothing to undo.
    pub fn undo_suggestion(&mut self) -> bool {
        let Some(snap) = self.before_suggestion.take() else {
            return false;
        };
        self.spaces = snap.spaces;
        self.current = snap.current;
        let mut in_space: HashSet<u64> = HashSet::new();
        for s in &mut self.spaces {
            s.windows.retain(|w| self.known.contains_key(w));
            in_space.extend(s.windows.iter().copied());
        }
        let mut fresh: Vec<u64> = self
            .known
            .keys()
            .copied()
            .filter(|w| !in_space.contains(w))
            .collect();
        fresh.sort_unstable();
        let cur = self.current;
        if let Some(s) = self.spaces.iter_mut().find(|s| s.id == cur) {
            s.windows.extend(fresh);
        }
        true
    }

    /// Switches to a space: its windows come back (the last one is raised),
    /// the other spaces' windows are minimised. Unknown id: nothing.
    pub fn go(&mut self, id: SpaceId) -> Vec<SpaceAction> {
        if !self.spaces.iter().any(|s| s.id == id) {
            return Vec::new();
        }
        self.current = id;
        let mut out = Vec::new();
        for s in self.spaces.iter().filter(|s| s.id == id) {
            let n = s.windows.len();
            for (i, w) in s.windows.iter().enumerate() {
                out.push(SpaceAction::Unminimise(*w));
                if i + 1 == n {
                    out.push(SpaceAction::Activate(*w));
                }
            }
        }
        for s in self.spaces.iter().filter(|s| s.id != id) {
            for w in &s.windows {
                out.push(SpaceAction::Minimise(*w));
            }
        }
        out
    }
}

/// The fallback grouping: one group per app, in the order apps first appear.
/// Every window lands in exactly one group, however many there are.
pub fn group_by_app(windows: &[WindowBrief]) -> Vec<WindowGroup> {
    let mut groups: Vec<WindowGroup> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for w in windows {
        let name = clean_label(&w.app, NAME_MAX);
        let name = name.trim();
        let name = if name.is_empty() {
            "Other".to_string()
        } else {
            name.to_string()
        };
        match index.get(&name) {
            Some(i) => groups[*i].ids.push(w.id),
            None => {
                index.insert(name.clone(), groups.len());
                groups.push(WindowGroup {
                    name,
                    ids: vec![w.id],
                });
            }
        }
    }
    groups
}

/// Checks a grouping the model gave back against the windows that were sent.
/// Any id that was not sent, or named twice, makes the whole reply garbage
/// (`None`). Windows left out are gathered into an "Other" group; names are
/// cleaned. A reply can only ever sort the windows it was given.
pub fn validate_groups(sent: &[WindowBrief], groups: Vec<WindowGroup>) -> Option<Vec<WindowGroup>> {
    let sent_ids: HashSet<u64> = sent.iter().map(|w| w.id).collect();
    let mut seen: HashSet<u64> = HashSet::new();
    let mut out: Vec<WindowGroup> = Vec::new();
    for g in groups {
        if g.ids.is_empty() {
            continue;
        }
        for id in &g.ids {
            if !sent_ids.contains(id) || !seen.insert(*id) {
                return None;
            }
        }
        let name = clean_label(&g.name, NAME_MAX);
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        out.push(WindowGroup {
            name: name.to_string(),
            ids: g.ids,
        });
    }
    if out.is_empty() && !sent.is_empty() {
        return None;
    }
    let rest: Vec<u64> = sent
        .iter()
        .map(|w| w.id)
        .filter(|id| !seen.contains(id))
        .collect();
    if !rest.is_empty() {
        out.push(WindowGroup {
            name: "Other".into(),
            ids: rest,
        });
    }
    Some(out)
}
