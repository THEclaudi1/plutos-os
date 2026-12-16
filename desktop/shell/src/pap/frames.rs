//! What the shell does to a page's PAP frames before its surface encodes
//! them (plain logic, no GTK, so it is tested anywhere):
//!
//! - Shell trees are see-only (Question 4's default): every node's action
//!   indices and every verb descriptor are dropped, whatever the page sent.
//!   The helper drops them again for a shell source.
//! - A shell surface is no window: its tree sits under the desktop root as
//!   `shell.<surface>`, and its root node carries the layer surface's
//!   screen bounds (F15). The page's other nodes keep their bounds in the
//!   surface's own pixels; the helper adds the root's origin.
//! - A shell page has no documents.

use pap_schema::MAX_PART_NODES;
use pikko_app_bridge::{PapPageFrame, PapPageNode, PapRect};

/// One shell page's frames, made see-only and placed on the screen.
#[derive(Debug, Default)]
pub struct SeeOnly {
    /// The page's root, from its last snapshot.
    root: Option<u64>,
    /// The bounds its root was last sent with.
    placed: Option<PapRect>,
    /// A snapshot's parts are under way (its root may be in any of them).
    in_parts: bool,
}

impl SeeOnly {
    pub fn new() -> SeeOnly {
        SeeOnly::default()
    }

    /// The page opened again: its next snapshot starts afresh.
    pub fn reset(&mut self) {
        *self = SeeOnly::default();
    }

    /// `f` as the shell passes it on: no action anywhere, no documents, and
    /// the root node at `screen` (the layer surface's screen bounds, when the
    /// surface is on a screen). A diff that doesn't touch the root moves it
    /// when the surface moved since its bounds were last sent.
    pub fn frame(&mut self, f: PapPageFrame, screen: Option<PapRect>) -> PapPageFrame {
        match f {
            PapPageFrame::Snapshot(mut s) => {
                s.actions = None;
                s.documents = None;
                // A new tree: where the old root was no longer counts.
                if !self.in_parts {
                    self.placed = None;
                }
                self.in_parts = s.more;
                self.root = Some(s.root);
                for n in &mut s.nodes {
                    n.actions = None;
                    if n.id == s.root {
                        self.place(n, screen);
                    }
                }
                PapPageFrame::Snapshot(s)
            }
            PapPageFrame::Diff(mut d) => {
                d.actions = None;
                let mut root_seen = false;
                for u in &mut d.upserts {
                    u.actions = None;
                    if Some(u.id) == self.root {
                        root_seen = true;
                        self.place(u, screen.or(self.placed));
                    }
                }
                if let (Some(root), false) = (self.root, root_seen)
                    && self.moved(screen)
                    && d.upserts.len() < MAX_PART_NODES
                {
                    let mut u = bare(root);
                    self.place(&mut u, screen);
                    d.upserts.push(u);
                }
                PapPageFrame::Diff(d)
            }
            other => other,
        }
    }

    /// Whether the root was last sent at bounds other than `screen` (the
    /// surface moved or changed size since, and no frame came to say so).
    pub fn moved(&self, screen: Option<PapRect>) -> bool {
        matches!((self.placed, screen), (Some(p), Some(s)) if p != s)
    }

    /// The root node goes at `at` (when known; else where the page says).
    fn place(&mut self, root: &mut PapPageNode, at: Option<PapRect>) {
        if let Some(b) = at {
            root.bounds = Some(b);
        }
        if root.bounds.is_some() {
            self.placed = root.bounds;
        }
    }
}

/// An upsert of node `id` that changes nothing.
fn bare(id: u64) -> PapPageNode {
    PapPageNode {
        id,
        key: None,
        role: None,
        role_raw: None,
        name: None,
        description: None,
        value: None,
        states: None,
        bounds: None,
        children: None,
        actions: None,
        relations: None,
        text: None,
        row_count: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pikko_app_bridge::{
        PapDiffFrame, PapParamKind, PapRisk, PapRole, PapSettleFrame, PapSnapshotFrame,
        PapUndoKind, ParamSpecView, VerbDescriptorView,
    };

    fn node(id: u64) -> PapPageNode {
        PapPageNode {
            id,
            key: None,
            role: None,
            role_raw: None,
            name: None,
            description: None,
            value: None,
            states: None,
            bounds: None,
            children: None,
            actions: None,
            relations: None,
            text: None,
            row_count: None,
        }
    }

    fn rect(x: i32, y: i32, w: i32, h: i32) -> PapRect {
        PapRect { x, y, w, h }
    }

    fn verb() -> VerbDescriptorView {
        VerbDescriptorView {
            index: 100,
            id: "dock.open".into(),
            label: "Open".into(),
            params: vec![ParamSpecView {
                name: "app".into(),
                kind: PapParamKind::String,
                choices: None,
            }],
            risk: PapRisk::Change,
            undo: PapUndoKind::None,
            shortcut: None,
        }
    }

    /// The dock's page: a root at its own (0, 0) and one pressable item.
    fn dock_snapshot() -> PapPageFrame {
        let mut root = node(1);
        root.role = Some(PapRole::Pane);
        root.bounds = Some(rect(0, 0, 1440, 96));
        root.children = Some(vec![2]);
        root.actions = Some(vec![1]);
        let mut files = node(2);
        files.role = Some(PapRole::Button);
        files.name = Some("Files".into());
        files.bounds = Some(rect(600, 16, 64, 64));
        files.actions = Some(vec![1, 2, 7, 100]);
        PapPageFrame::Snapshot(PapSnapshotFrame {
            seq: 1,
            root: 1,
            nodes: vec![root, files],
            focus: None,
            actions: Some(vec![verb()]),
            more: false,
            documents: Some(vec!["tok-1".into()]),
        })
    }

    fn diff(seq: u64, upserts: Vec<PapPageNode>) -> PapPageFrame {
        PapPageFrame::Diff(PapDiffFrame {
            seq,
            upserts,
            removed: Vec::new(),
            focus: None,
            actions: Some(vec![verb()]),
            more: false,
        })
    }

    fn snapshot_of(f: &PapPageFrame) -> &PapSnapshotFrame {
        match f {
            PapPageFrame::Snapshot(s) => s,
            other => panic!("not a snapshot: {other:?}"),
        }
    }

    fn diff_of(f: &PapPageFrame) -> &PapDiffFrame {
        match f {
            PapPageFrame::Diff(d) => d,
            other => panic!("not a diff: {other:?}"),
        }
    }

    const DOCK: PapRect = PapRect {
        x: 0,
        y: 804,
        w: 1440,
        h: 96,
    };

    #[test]
    fn shell_snapshots_carry_no_actions_verbs_or_documents() {
        let mut s = SeeOnly::new();
        let out = s.frame(dock_snapshot(), Some(DOCK));
        let snap = snapshot_of(&out);
        assert_eq!(snap.actions, None);
        assert_eq!(snap.documents, None);
        for n in &snap.nodes {
            assert_eq!(n.actions, None, "node {}", n.id);
        }
        // Everything else is the page's.
        assert_eq!(snap.nodes[1].name.as_deref(), Some("Files"));
        assert_eq!(snap.nodes[1].bounds, Some(rect(600, 16, 64, 64)));
    }

    #[test]
    fn the_root_carries_the_layer_surfaces_screen_bounds() {
        let mut s = SeeOnly::new();
        let out = s.frame(dock_snapshot(), Some(DOCK));
        assert_eq!(snapshot_of(&out).nodes[0].bounds, Some(DOCK));
        assert!(!s.moved(Some(DOCK)));
        // Not on a screen yet: the page's own bounds stay.
        let mut s = SeeOnly::new();
        let out = s.frame(dock_snapshot(), None);
        assert_eq!(
            snapshot_of(&out).nodes[0].bounds,
            Some(rect(0, 0, 1440, 96))
        );
        assert!(s.moved(Some(DOCK)));
        assert!(!s.moved(None));
    }

    #[test]
    fn shell_diffs_carry_no_actions_and_keep_the_root_placed() {
        let mut s = SeeOnly::new();
        s.frame(dock_snapshot(), Some(DOCK));
        // The page says its root grew (in its own pixels) and an item gained
        // a verb: the root stays at the surface's screen bounds, no verb.
        let mut root = node(1);
        root.bounds = Some(rect(0, 0, 1440, 200));
        let mut files = node(2);
        files.actions = Some(vec![1]);
        let grown = rect(0, 700, 1440, 200);
        let out = s.frame(diff(2, vec![root, files]), Some(grown));
        let d = diff_of(&out);
        assert_eq!(d.actions, None);
        assert_eq!(d.upserts[0].bounds, Some(grown));
        assert_eq!(d.upserts[1].actions, None);
        assert!(!s.moved(Some(grown)));
    }

    #[test]
    fn a_diff_moves_the_root_when_the_surface_moved() {
        let mut s = SeeOnly::new();
        s.frame(dock_snapshot(), Some(DOCK));
        let moved = rect(1440, 804, 1440, 96);
        assert!(s.moved(Some(moved)));
        let mut files = node(2);
        files.name = Some("Files, running".into());
        let out = s.frame(diff(2, vec![files]), Some(moved));
        let d = diff_of(&out);
        let root = d.upserts.iter().find(|u| u.id == 1).expect("a root upsert");
        assert_eq!(root.bounds, Some(moved));
        // Only its bounds: nothing else of the root changes.
        assert_eq!(
            PapPageNode {
                bounds: None,
                ..root.clone()
            },
            node(1)
        );
        assert!(!s.moved(Some(moved)));
        // Not moved: no root upsert is added.
        let out = s.frame(diff(3, vec![node(2)]), Some(moved));
        assert_eq!(diff_of(&out).upserts.len(), 1);
    }

    #[test]
    fn a_full_diff_is_left_full() {
        let mut s = SeeOnly::new();
        s.frame(dock_snapshot(), Some(DOCK));
        let full: Vec<PapPageNode> = (2..2 + MAX_PART_NODES as u64).map(node).collect();
        let out = s.frame(diff(2, full), Some(rect(0, 700, 1440, 200)));
        assert_eq!(diff_of(&out).upserts.len(), MAX_PART_NODES);
        // Still to be told: the page is asked for a snapshot instead.
        assert!(s.moved(Some(rect(0, 700, 1440, 200))));
    }

    #[test]
    fn a_new_snapshot_forgets_where_the_old_root_was() {
        let mut s = SeeOnly::new();
        s.frame(dock_snapshot(), Some(DOCK));
        let PapPageFrame::Snapshot(mut again) = dock_snapshot() else {
            unreachable!()
        };
        again.seq = 5;
        again.nodes[0].bounds = None;
        s.frame(PapPageFrame::Snapshot(again), None);
        assert!(!s.moved(Some(rect(1, 2, 3, 4))));
        // In parts: the root in the first part stays placed through the rest.
        let PapPageFrame::Snapshot(mut first) = dock_snapshot() else {
            unreachable!()
        };
        first.more = true;
        let mut rest = first.clone();
        rest.seq = 2;
        rest.more = false;
        rest.nodes.remove(0);
        s.frame(PapPageFrame::Snapshot(first), Some(DOCK));
        s.frame(PapPageFrame::Snapshot(rest), Some(DOCK));
        assert!(!s.moved(Some(DOCK)));
        assert!(s.moved(Some(rect(0, 0, 1, 1))));
    }

    #[test]
    fn other_frames_pass_and_reset_forgets_the_root() {
        let mut s = SeeOnly::new();
        s.frame(dock_snapshot(), Some(DOCK));
        let settle = PapPageFrame::Settle(PapSettleFrame { seq: 2, busy: true });
        assert_eq!(s.frame(settle.clone(), Some(DOCK)), settle);
        s.reset();
        assert!(!s.moved(Some(rect(5, 5, 5, 5))));
        // No root known: a diff gets no root upsert.
        let out = s.frame(diff(1, vec![node(2)]), Some(DOCK));
        assert_eq!(diff_of(&out).upserts.len(), 1);
    }
}
