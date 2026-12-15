//! Snapshots in parts (engineering call "Snapshots in parts", F2, F47).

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
/// - The one lossy case: a single node too big for a part even alone (a
///   list of tens of thousands of children sent without viewport-only) has
///   its `text.line_starts`, then `children`, `relations` and `actions` cut
///   at the end until it fits. A document path over 4 KiB is dropped, and a
///   new string over 4 KiB is cut, as the string table would cut it.
///
/// Give the parts seqs with [`crate::encode_parts`].
pub fn split_snapshot(s: pb::Snapshot, max_part_bytes: usize, max_part_nodes: usize) -> Vec<Body> {
    let max_bytes = max_part_bytes.max(MIN_PART_BYTES);
    let max_nodes = max_part_nodes.max(1);
    let long_limit = crate::LONG_VALUE_BYTES.min(max_bytes / 2);

    let pb::Snapshot {
        root,
        mut nodes,
        focus,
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
    // the last part can take focus without a second pass.
    let skeleton = pb::Snapshot {
        root,
        focus,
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
    // A node, with its 1-byte tag and up to 3-byte length, fits a part alone.
    let node_budget = max_bytes - parts.base_len - 4;
    for mut n in nodes {
        fit_node(&mut n, node_budget);
        parts.make_room(field_len(n.encoded_len()), true, max_nodes);
        parts.cur.nodes.push(n);
    }
    for a in actions {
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
/// [`split_snapshot`]).
fn fit_node(n: &mut pb::Node, budget: usize) {
    if n.encoded_len() <= budget {
        return;
    }
    if let Some(t) = &mut n.text {
        t.line_starts.clear();
    }
    // Keep the share of the list that fits (entries are about the same
    // size); always drop at least one, so the loop ends.
    loop {
        let len = n.encoded_len();
        if len <= budget {
            return;
        }
        let cut = |v: usize| (v * budget / len).min(v - 1);
        if let Some(c) = n.children.as_mut().filter(|c| !c.ids.is_empty()) {
            c.ids.truncate(cut(c.ids.len()));
        } else if let Some(r) = n.relations.as_mut().filter(|r| !r.relations.is_empty()) {
            r.relations.truncate(cut(r.relations.len()));
        } else if let Some(a) = n.actions.as_mut().filter(|a| !a.values.is_empty()) {
            a.values.truncate(cut(a.values.len()));
        } else {
            return;
        }
    }
}
