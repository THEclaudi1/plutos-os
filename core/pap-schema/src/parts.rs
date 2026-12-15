//! Snapshots in parts (engineering call "Snapshots in parts", F2, F47).

use std::collections::HashMap;

use prost::Message;
use prost::encoding::encoded_len_varint;

use crate::frame::Body;
use crate::pb;
use crate::strings::{MAX_STRING_BYTES, truncate};

/// `max_part_bytes` is raised to at least this, so one string of
/// [`MAX_STRING_BYTES`] always fits in a part.
const MIN_PART_BYTES: usize = 8 * 1024;
/// Room for a `TextDelta`'s fields other than the inserted text.
const DELTA_OVERHEAD: usize = 32;

/// Splits a snapshot into frame bodies of at most `max_part_bytes` (body
/// bytes, header excluded) and `max_part_nodes` nodes each.
///
/// - Parts are `Snapshot`s; every one carries `root`, and all but the last
///   have `more = true`. The last part carries `focus`.
/// - `new_strings` ride first, in order, so every ref a part's nodes use has
///   arrived by the end of that part. Then come the nodes in their order,
///   then the action descriptors, then the documents.
/// - A text value over `LONG_VALUE_BYTES` (or half a part, if parts are
///   smaller) is sent as `""` on its node; the text follows as `TextDelta`
///   inserts after the node parts, each at most `max_part_bytes`, and the
///   last body is an empty `Snapshot` with `more = false` (F2).
/// - Invariant, for any input: every body encodes to at most
///   `max_part_bytes` and holds at most `max_part_nodes` nodes. Where an
///   item can't fit a part even alone, the splitter cuts it:
///   - a node (a list of tens of thousands of children sent without
///     viewport-only) loses its `text.line_starts`, then the end of its
///     `relations`, `actions` and, last, `children`. When children are cut,
///     `row_count` is set to the original child count if it was unset, and
///     the cut children's subtrees are left out, so no node is unreachable.
///     Nothing is left pointing at them: a focus inside them moves to the
///     cut node, and relation targets among them are dropped;
///   - an action descriptor loses the end of its longest `choices` lists;
///     one that still can't fit (a huge id or shortcut), or whose choices
///     would be cut to none, is left out;
///   - a document path over 4 KiB is left out, and a new string over 4 KiB is
///     cut, as the string table would cut it.
///
/// Give the parts seqs with [`crate::encode_parts`].
pub fn split_snapshot(s: pb::Snapshot, max_part_bytes: usize, max_part_nodes: usize) -> Vec<Body> {
    let max_bytes = max_part_bytes.max(MIN_PART_BYTES);
    let max_nodes = max_part_nodes.max(1);
    let long_limit = crate::LONG_VALUE_BYTES.min(max_bytes / 2);

    let pb::Snapshot {
        root,
        mut nodes,
        mut focus,
        new_strings,
        actions,
        more: _,
        documents,
    } = s;

    let mut long = Vec::new();
    for n in &mut nodes {
        if let Some(pb::Value {
            kind: Some(pb::value::Kind::Text(t)),
        }) = &mut n.value
            && t.len() > long_limit
        {
            long.push((n.id, std::mem::take(t)));
        }
    }

    // Every part is costed as if it carried root, focus and more = true, so
    // the last part can take focus without a second pass. Focus is costed at
    // its largest, since a cut may move it to another node.
    let skeleton = pb::Snapshot {
        root,
        focus: focus.map(|_| u64::MAX),
        more: true,
        ..Default::default()
    };
    let mut parts = Parts {
        bodies: Vec::new(),
        cur: pb::Snapshot {
            root,
            more: true,
            ..Default::default()
        },
        cur_len: skeleton.encoded_len(),
        cur_items: 0,
        base_len: skeleton.encoded_len(),
        max_bytes,
    };

    for st in new_strings {
        let st = truncate(&st, MAX_STRING_BYTES).to_string();
        parts.make_room(field_len(st.len()), false, max_nodes);
        parts.cur.new_strings.push(st);
    }
    // An item of at most `item_budget` bytes, plus its 1-byte tag and up to
    // 3-byte length, fits a part alone.
    let item_budget = max_bytes - parts.base_len - 4;
    let mut cut_children = Vec::new();
    for n in &mut nodes {
        let id = n.id;
        cut_children.extend(fit_node(n, item_budget).into_iter().map(|c| (c, id)));
    }
    if !cut_children.is_empty() {
        // Nothing may point at a node that is left out: drop the nodes and
        // their long values, move focus to the node whose children were cut,
        // and drop relation targets. (Documents are file paths, not ids.)
        let gone = subtrees(&nodes, cut_children, root);
        nodes.retain(|n| !gone.contains_key(&n.id));
        long.retain(|(id, _)| !gone.contains_key(id));
        focus = focus.map(|f| kept_ancestor(f, &gone));
        for n in &mut nodes {
            if let Some(rl) = &mut n.relations {
                for r in &mut rl.relations {
                    r.targets.retain(|t| !gone.contains_key(t));
                }
                rl.relations.retain(|r| !r.targets.is_empty());
            }
        }
    }
    for n in nodes {
        // fit_node leaves at most a value of half a part plus small fields.
        debug_assert!(n.encoded_len() <= item_budget);
        parts.make_room(field_len(n.encoded_len()), true, max_nodes);
        parts.cur.nodes.push(n);
    }
    for mut a in actions {
        if !fit_action(&mut a, item_budget) {
            continue;
        }
        parts.make_room(field_len(a.encoded_len()), false, max_nodes);
        parts.cur.actions.push(a);
    }
    for d in documents {
        if d.len() > MAX_STRING_BYTES {
            continue;
        }
        parts.make_room(field_len(d.len()), false, max_nodes);
        parts.cur.documents.push(d);
    }

    let Parts {
        mut bodies,
        mut cur,
        ..
    } = parts;
    if !long.is_empty() {
        bodies.push(Body::Snapshot(cur));
        let chunk = max_bytes - DELTA_OVERHEAD;
        for (node, text) in long {
            let mut start: u32 = 0;
            let mut rest = text.as_str();
            while !rest.is_empty() {
                let piece = truncate(rest, chunk);
                rest = &rest[piece.len()..];
                bodies.push(Body::TextDelta(pb::TextDelta {
                    node,
                    start,
                    delete_len: 0,
                    insert: piece.to_string(),
                }));
                start = start.saturating_add(piece.chars().count() as u32);
            }
        }
        cur = pb::Snapshot {
            root,
            ..Default::default()
        };
    }
    cur.focus = focus;
    cur.more = false;
    bodies.push(Body::Snapshot(cur));
    bodies
}

struct Parts {
    bodies: Vec<Body>,
    cur: pb::Snapshot,
    cur_len: usize,
    cur_items: usize,
    base_len: usize,
    max_bytes: usize,
}

impl Parts {
    /// Closes the current part if an item of `len` bytes (or one more node)
    /// would not fit, then counts the item into the current part.
    fn make_room(&mut self, len: usize, is_node: bool, max_nodes: usize) {
        let full =
            self.cur_len + len > self.max_bytes || (is_node && self.cur.nodes.len() >= max_nodes);
        if full && self.cur_items > 0 {
            let next = pb::Snapshot {
                root: self.cur.root,
                more: true,
                ..Default::default()
            };
            let done = std::mem::replace(&mut self.cur, next);
            self.bodies.push(Body::Snapshot(done));
            self.cur_len = self.base_len;
            self.cur_items = 0;
        }
        self.cur_len += len;
        self.cur_items += 1;
    }
}

/// The bytes a length-delimited field of `len` content bytes takes (tag < 16).
fn field_len(len: usize) -> usize {
    1 + encoded_len_varint(len as u64) + len
}

/// Cuts the lists of a node that can't fit a part alone (see
/// [`split_snapshot`]). Returns the ids of the children it cut.
fn fit_node(n: &mut pb::Node, budget: usize) -> Vec<u64> {
    let mut cut_children = Vec::new();
    if n.encoded_len() <= budget {
        return cut_children;
    }
    if let Some(t) = &mut n.text {
        t.line_starts.clear();
    }
    // Keep the share of the list that fits (entries are about the same
    // size); always drop at least one, so the loop ends.
    loop {
        let len = n.encoded_len();
        if len <= budget {
            return cut_children;
        }
        let keep = |v: usize| (v * budget / len).min(v - 1);
        // Children go last: they carry the tree, the others only extras.
        if let Some(r) = n.relations.as_mut().filter(|r| !r.relations.is_empty()) {
            r.relations.truncate(keep(r.relations.len()));
        } else if let Some(a) = n.actions.as_mut().filter(|a| !a.values.is_empty()) {
            a.values.truncate(keep(a.values.len()));
        } else if let Some(c) = n.children.as_mut().filter(|c| !c.ids.is_empty()) {
            if n.row_count.is_none() {
                n.row_count = Some(u32::try_from(c.ids.len()).unwrap_or(u32::MAX));
            }
            let k = keep(c.ids.len());
            cut_children.extend(c.ids.drain(k..));
        } else {
            return cut_children;
        }
    }
}

/// Every node left out by a cut: the cut children `(child, cut node)` and
/// everything under them, by the nodes' children lists, each mapped to the
/// node whose children were cut.
///
/// A tree gives each node one parent, so each left-out node is reached from
/// one cut only. A hostile "tree" that lists a node under two parents just
/// loses that node (the first cut found wins); the root is never left out,
/// even if it is listed as a child.
fn subtrees(nodes: &[pb::Node], cut: Vec<(u64, u64)>, root: u64) -> HashMap<u64, u64> {
    let children: HashMap<u64, &[u64]> = nodes
        .iter()
        .map(|n| (n.id, n.children.as_ref().map_or(&[][..], |c| &c.ids[..])))
        .collect();
    let mut gone = HashMap::new();
    let mut todo = cut;
    while let Some((id, cut_node)) = todo.pop() {
        if id == root || gone.contains_key(&id) {
            continue;
        }
        gone.insert(id, cut_node);
        if let Some(kids) = children.get(&id) {
            todo.extend(kids.iter().map(|&k| (k, cut_node)));
        }
    }
    gone
}

/// `id`, or if it was left out, the nearest kept node whose children were
/// cut above it. Nested cuts are followed; the walk is bounded so a hostile
/// cycle can't loop.
fn kept_ancestor(mut id: u64, gone: &HashMap<u64, u64>) -> u64 {
    for _ in 0..=gone.len() {
        match gone.get(&id) {
            Some(&up) => id = up,
            None => return id,
        }
    }
    id
}

/// Cuts the longest `choices` lists of a descriptor that can't fit a part
/// alone. Returns false, and the descriptor is left out, when it still can't
/// fit (a huge id, shortcut or parameter name) or a list would be cut to
/// nothing.
fn fit_action(a: &mut pb::ActionDescriptor, budget: usize) -> bool {
    loop {
        let len = a.encoded_len();
        if len <= budget {
            return true;
        }
        let Some(p) = a
            .params
            .iter_mut()
            .filter(|p| !p.choices.is_empty())
            .max_by_key(|p| p.encoded_len())
        else {
            return false;
        };
        let v = p.choices.len();
        p.choices.truncate((v * budget / len).min(v - 1));
        if p.choices.is_empty() {
            // A one-of with nothing to choose can't be called.
            return false;
        }
    }
}
