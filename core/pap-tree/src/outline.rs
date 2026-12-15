//! The outline lines the model reads.
//!
//! A line is `<change> <ref> <role> "<name>" <state words> = "<value>"`, for
//! example `~ [save] button "Save" enabled`:
//!
//! - an empty name is left out with its quotes; an unknown role reads
//!   `generic "<raw role>"`;
//! - `enabled` is shown only when it changes; `disabled` (on controls),
//!   `focused`, `selected`, `checked`, `expanded`, `busy`, `required`,
//!   `invalid` and `hidden` whenever set;
//! - the value is shown as `= "<first 80 characters>"` (numbers bare), never
//!   for a secure node;
//! - a list, grid or table sent viewport-only adds `<n> rows` (and, in the
//!   compact outline, `, <m> shown`).
//!
//! Names, values and raw roles are app text. Each goes through `one_line`
//! (control characters and line separators become spaces), is cut at 80
//! characters with a `…` mark, and has `"` and `\` escaped, so no app text
//! can end its quotes or start a line of its own. Keys are used as refs only
//! when they are short and plain (see [`Refs`]).

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::mirror::Mirror;
use crate::node::{Node, NodeValue, Role, States};
use crate::roles::{is_control, role_name};

/// App text is cut at this many characters.
const TEXT_CAP: usize = 80;
/// A raw role string is cut at this many characters.
const RAW_ROLE_CAP: usize = 40;
/// A key longer than this is not used as a ref.
const MAX_REF_KEY: usize = 64;

/// How a node changed, for its outline line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Added,
    Changed,
    Removed,
}

impl Change {
    fn mark(self) -> char {
        match self {
            Change::Added => '+',
            Change::Changed => '~',
            Change::Removed => '-',
        }
    }
}

/// What part of the tree the compact outline shows. Also the wire type of
/// `PapRead.shape` (Task 4, F29); roles are JSON names ("GenericContainer").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shape {
    /// Show nodes at most this many printed levels below the root.
    pub depth: Option<u16>,
    /// Nodes of these roles get no line; their children move up a level.
    #[serde(with = "crate::roles::json_names")]
    pub skip_roles: Vec<Role>,
    /// Leave out offscreen nodes and everything under them.
    pub viewport_only: bool,
}

/// One node's line. With [`Change::Changed`] it names `enabled` when the
/// node is an enabled control, as the line for a control that just became
/// enabled; [`outline_diff`] names it only when it did change. A removed
/// node's line has no state words and no value.
pub fn outline_line(change: Change, n: &Node, refname: &str) -> String {
    let show_enabled = change == Change::Changed && shows_enabled(n);
    let mut out = String::new();
    out.push(change.mark());
    out.push(' ');
    write_line(
        &mut out,
        n,
        refname,
        change != Change::Removed,
        show_enabled,
    );
    out
}

/// The outline lines for what changed from `before` to `after`, one per
/// node, in reading order: added and changed nodes, then the top of each
/// removed subtree. Refs come from `refs` (built for `after`); a removed
/// node is named by its key if that key was unique before and is not in use
/// now, else by `#id`. Empty when nothing the model sees changed.
pub fn outline_diff(before: &Mirror, after: &Mirror, refs: &Refs) -> String {
    let (bt, at) = (before.tree(), after.tree());
    let mut lines: Vec<String> = Vec::new();
    let mut hidden: HashSet<u64> = HashSet::new();
    for (id, parent, _) in at.walk() {
        // Nothing under a hidden node is shown.
        if parent.is_some_and(|p| hidden.contains(&p)) {
            hidden.insert(id);
            continue;
        }
        let n = &at.nodes[&id];
        if n.states.contains(States::HIDDEN) {
            hidden.insert(id);
        }
        let refname = refs.name(id);
        match bt.nodes.get(&id) {
            None => lines.push(outline_line(Change::Added, n, &refname)),
            Some(b) if seen_key(b) != seen_key(n) => {
                let enabled_now = shows_enabled(n) && !shows_enabled(b);
                let mut l = String::from("~ ");
                write_line(&mut l, n, &refname, true, enabled_now);
                lines.push(l);
            }
            Some(_) => {}
        }
    }
    let mut before_keys: HashMap<&str, usize> = HashMap::new();
    for n in bt.nodes.values() {
        if let Some(k) = n.key.as_deref() {
            *before_keys.entry(k).or_default() += 1;
        }
    }
    for (id, parent, _) in bt.walk() {
        if at.nodes.contains_key(&id) || !parent.is_none_or(|p| at.nodes.contains_key(&p)) {
            continue;
        }
        let n = &bt.nodes[&id];
        let refname = match n.key.as_deref() {
            Some(k)
                if usable_key(k) && before_keys.get(k) == Some(&1) && refs.resolve(k).is_none() =>
            {
                format!("[{k}]")
            }
            _ => format!("[#{id}]"),
        };
        lines.push(outline_line(Change::Removed, n, &refname));
    }
    lines.join("\n")
}

/// The whole tree as indented lines (two spaces a level), shaped by
/// `shape`. A hidden node's children are never shown.
pub fn compact_outline(m: &Mirror, shape: &Shape, refs: &Refs) -> String {
    let t = m.tree();
    let shown = |n: &Node| !(shape.viewport_only && n.states.contains(States::OFFSCREEN));
    let mut out = String::new();
    let mut seen: HashSet<u64> = HashSet::new();
    let mut stack: Vec<(u64, usize)> = vec![(t.root, 0)];
    while let Some((id, depth)) = stack.pop() {
        let Some(n) = t.nodes.get(&id) else {
            continue;
        };
        if !seen.insert(id) || !shown(n) || shape.depth.is_some_and(|d| depth > usize::from(d)) {
            continue;
        }
        let child_depth = if shape.skip_roles.contains(&n.role) {
            depth
        } else {
            if !out.is_empty() {
                out.push('\n');
            }
            for _ in 0..depth {
                out.push_str("  ");
            }
            write_line(&mut out, n, &refs.name(id), true, false);
            if n.row_count.is_some() {
                let visible = n
                    .children
                    .iter()
                    .filter(|c| t.nodes.get(c).is_some_and(&shown))
                    .count();
                let _ = write!(out, ", {visible} shown");
            }
            depth + 1
        };
        if n.states.contains(States::HIDDEN) {
            continue;
        }
        for &c in n.children.iter().rev() {
            if !seen.contains(&c) {
                stack.push((c, child_depth));
            }
        }
    }
    out
}

/// The names the model uses for nodes: `[key]` for a key that is unique in
/// the mirror (and plain: ASCII letters, digits and `._-:/`, at most 64
/// characters, not all digits), else `[#id]`.
#[derive(Debug, Clone, Default)]
pub struct Refs {
    by_key: HashMap<String, u64>,
    key_of: HashMap<u64, String>,
    ids: HashSet<u64>,
}

impl Refs {
    pub fn new(m: &Mirror) -> Refs {
        let mut count: HashMap<&str, (usize, u64)> = HashMap::new();
        let mut ids = HashSet::with_capacity(m.len());
        for n in m.iter() {
            ids.insert(n.id);
            if let Some(k) = n.key.as_deref().filter(|k| usable_key(k)) {
                let e = count.entry(k).or_insert((0, n.id));
                e.0 += 1;
            }
        }
        let mut refs = Refs {
            ids,
            ..Refs::default()
        };
        for (k, (c, id)) in count {
            if c == 1 {
                refs.by_key.insert(k.to_string(), id);
                refs.key_of.insert(id, k.to_string());
            }
        }
        refs
    }

    /// `[key]` or `[#id]`.
    pub fn name(&self, id: u64) -> String {
        match self.key_of.get(&id) {
            Some(k) => format!("[{k}]"),
            None => format!("[#{id}]"),
        }
    }

    /// The node a ref names: `save`, `[save]`, `#45`, `45` or `[#45]`.
    /// `None` for a key that is not unique or a node not in the mirror.
    pub fn resolve(&self, s: &str) -> Option<u64> {
        let s = s.trim();
        let s = s
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(s);
        let digits = s.strip_prefix('#').unwrap_or(s);
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            let id = digits.parse().ok()?;
            return self.ids.contains(&id).then_some(id);
        }
        self.by_key.get(s).copied()
    }
}

/// A key that can stand in a `[key]` ref without being read as anything
/// else: plain characters, short, and not an id.
fn usable_key(k: &str) -> bool {
    !k.is_empty()
        && k.len() <= MAX_REF_KEY
        && k.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-:/".contains(&b))
        && !k.bytes().all(|b| b.is_ascii_digit())
}

fn disabled(n: &Node) -> bool {
    !n.states.contains(States::ENABLED) && (is_control(n.role) || !n.actions.is_empty())
}

fn shows_enabled(n: &Node) -> bool {
    n.states.contains(States::ENABLED) && (is_control(n.role) || !n.actions.is_empty())
}

/// The state words, in order.
const STATE_WORDS: [(States, &str); 8] = [
    (States::FOCUSED, "focused"),
    (States::SELECTED, "selected"),
    (States::CHECKED, "checked"),
    (States::EXPANDED, "expanded"),
    (States::BUSY, "busy"),
    (States::REQUIRED, "required"),
    (States::INVALID, "invalid"),
    (States::HIDDEN, "hidden"),
];

/// What the model sees of a node, to tell whether its line changed.
#[derive(PartialEq)]
struct Seen<'a> {
    key: Option<&'a str>,
    role: Role,
    role_raw: Option<&'a str>,
    name: &'a str,
    value: Option<&'a NodeValue>,
    row_count: Option<u32>,
    states: States,
    disabled: bool,
}

fn seen_key(n: &Node) -> Seen<'_> {
    let mut states = States::empty();
    for (bit, _) in STATE_WORDS {
        states |= n.states & bit;
    }
    Seen {
        key: n.key.as_deref(),
        role: n.role,
        role_raw: n.role_raw.as_deref(),
        name: &n.name,
        value: if n.is_secure() {
            None
        } else {
            n.value.as_ref()
        },
        row_count: n.row_count,
        states,
        disabled: disabled(n),
    }
}

/// Everything after the change mark. `details`: state words, value and
/// rows; `enabled`: name `enabled` too.
fn write_line(out: &mut String, n: &Node, refname: &str, details: bool, enabled: bool) {
    out.push_str(refname);
    out.push(' ');
    out.push_str(role_name(n.role, n.role_raw.as_deref()));
    if n.role == Role::Unknown
        && let Some(raw) = n.role_raw.as_deref()
    {
        out.push(' ');
        quoted(out, raw, RAW_ROLE_CAP);
    }
    if !n.name.is_empty() {
        out.push(' ');
        quoted(out, &n.name, TEXT_CAP);
    }
    if !details {
        return;
    }
    if enabled {
        out.push_str(" enabled");
    }
    if disabled(n) {
        out.push_str(" disabled");
    }
    for (bit, word) in STATE_WORDS {
        if n.states.contains(bit) {
            out.push(' ');
            out.push_str(word);
        }
    }
    if !n.is_secure() {
        match &n.value {
            Some(NodeValue::Text(t)) => {
                out.push_str(" = ");
                quoted(out, t, TEXT_CAP);
            }
            Some(NodeValue::Number(x)) => {
                let _ = write!(out, " = {x}");
            }
            None => {}
        }
    }
    if let Some(rows) = n.row_count {
        let _ = write!(out, " {rows} rows");
    }
}

/// `s` in quotes: one line, at most `cap` characters (then `…`), with `"`
/// and `\` escaped.
fn quoted(out: &mut String, s: &str, cap: usize) {
    out.push('"');
    for (i, c) in s.chars().enumerate() {
        if i == cap {
            out.push('…');
            break;
        }
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            // `one_line`: control characters and the Unicode line and
            // paragraph separators become spaces.
            c if c.is_control() || c == '\u{2028}' || c == '\u{2029}' => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
}
