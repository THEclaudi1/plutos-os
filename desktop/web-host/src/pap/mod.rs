//! PAP for web pages: the host side of a page's tree (F14).
//!
//! A page's provider (`desktop/ui/src/lib/pap`) sends JSON frames through its
//! bridge. A [`PapSurface`] takes them, checks them, interns their strings,
//! encodes them as PAP protobuf frames with `pap-schema` and hands them to its
//! [`Carrier`] (the interim socket in stage 2, the ring in stage 3). Invokes
//! come back the other way and reach the page as `pap_invoke` events. It
//! lives here, in web-host, because both the app host and the shell use it.
//!
//! A page is untrusted, so the surface trusts nothing it says beyond the page
//! itself:
//!
//! - Every frame is checked before anything is sent: its page seq follows the
//!   last one, its ids are in the page's own space ([`Layout`]), and the
//!   frames it becomes apply cleanly to the surface's own copy of what the
//!   helper holds (a `pap_tree::Mirror`, with the helper's rules and limits).
//!   A frame that fails is refused (the page starts over with `pap_open` and
//!   a snapshot) and nothing of it is sent; if strings were interned for it
//!   the surface resends its last good tree, so the helper and the surface
//!   never disagree about the string table.
//! - A secure node's value never leaves: it is dropped from upserts and text
//!   deltas, whatever the page sends.
//! - A page's snapshot parts are held until the last one; the tree goes out
//!   as fresh parts (`Mirror::to_snapshot`), so one source's snapshot can
//!   replace its own subtree in a merged tree without touching another's.
//! - A split change (diff frames with `more`) is held until its last frame,
//!   at most [`MAX_HELD_FRAMES`] frames.
//! - Invokes are checked (ids a JS number holds, finite numbers, bounded
//!   params) and routed to the source that owns the node or verb; a source
//!   may answer only the invokes it was sent.
//!
//! Seqs (F12): the page numbers its frames; the surface numbers its own,
//! keeps page seq -> surface seq for recent frames, and translates an
//! invoke result's `resultSeq`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::{Rc, Weak};

use pap_schema::{
    Body, Frame, HEADER_LEN, Header, MAX_PART_BYTES, MAX_STRING_BYTES, SCHEMA_VERSION, StringTable,
    decode_frame, encode_frame, pb,
};
use pap_tree::{Action, Mirror, Node, Role};
use pikko_app_bridge::{
    AppError, MAX_PAP_DOCUMENTS, MAX_PAP_REQUEST_ID, MAX_PAP_RESULT_MESSAGE_BYTES, PapDiffFrame,
    PapPageFrame, PapPageInvoke, PapPageResult, PapParam, PapSnapshotFrame, pap_invoke_event,
    pap_observed_event,
};

mod encode;

pub use encode::{Layout, MERGED_ROOT};
use encode::{Secrecy, action_pb, cut_diff, diff_parts, drop_secrets, held_cost, node_pb, status};

/// Where a surface's frames go and its invokes come from. There is one
/// carrier per surface, so frames carry no surface tag.
pub trait Carrier {
    /// One encoded frame (header and body), in order.
    fn send(&self, frame: Vec<u8>);
    /// Calls `f` with each invoke for this surface.
    fn on_invoke(&self, f: Box<dyn Fn(pb::Invoke)>);
    /// Calls `f` when the surface starts or stops being observed. The
    /// default never does: nobody observes.
    fn on_observed(&self, f: Box<dyn Fn(bool)>) {
        let _ = f;
    }
}

/// The carrier of a surface nobody reads: it drops every frame and never
/// sends an invoke.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullCarrier;

impl Carrier for NullCarrier {
    fn send(&self, _frame: Vec<u8>) {}
    fn on_invoke(&self, _f: Box<dyn Fn(pb::Invoke)>) {}
}

/// The most diff frames of one split change a source may have held, and
/// about the most memory they may take (the helper's own limit for a held
/// change, `pap_tree::MAX_HELD_BYTES`).
pub const MAX_HELD_FRAMES: usize = 128;
pub const MAX_HELD_BYTES: usize = pap_tree::MAX_HELD_BYTES;
/// The most invokes waiting for their result.
const MAX_OUTSTANDING: usize = 256;
/// Page seq -> surface seq entries kept per source.
const SEQ_MAP: usize = 1_024;
/// The most params one invoke may carry, and the longest change id.
const MAX_PARAMS: usize = 64;
const MAX_CHANGE_ID: usize = 128;
/// An undo token longer than this (bytes) is answered FAILED.
pub const MAX_UNDO_TOKEN_BYTES: usize = 256;

/// One page's tree, a window's or an Office tab's, as the surface sees it.
#[derive(Default)]
struct Source {
    phase: Phase,
    /// The page seq of the last frame taken.
    last: u64,
    /// The snapshot sequence in progress.
    scratch: Option<Scratch>,
    /// The frames of a split change so far, and their page seqs.
    held: Vec<PapDiffFrame>,
    /// About the memory `held` takes ([`held_cost`]).
    held_cost: usize,
    /// Page seq -> the surface seq that shows it.
    seqs: BTreeMap<u64, u64>,
    /// The source's root in the surface's ids, once its tree went out.
    root: Option<u64>,
    /// Paths of its open documents (from tokens the host issued).
    documents: Vec<String>,
    busy: bool,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    /// Waiting for a snapshot.
    #[default]
    Fresh,
    /// Snapshot parts are arriving (in `scratch`).
    InSnapshot,
    /// Its tree is out; diffs and deltas follow.
    Live,
    /// A frame was refused: everything is dropped until `pap_open`.
    Broken,
}

/// A snapshot sequence being put together, with its own string table and
/// seqs, in a mirror that checks it as the helper would.
struct Scratch {
    mirror: Mirror,
    strings: StringTable,
    seq: u64,
    seqs: Vec<u64>,
    documents: Vec<String>,
}

impl Scratch {
    fn new() -> Scratch {
        Scratch {
            mirror: Mirror::new(),
            strings: StringTable::default(),
            seq: 0,
            seqs: Vec::new(),
            documents: Vec::new(),
        }
    }

    fn apply(&mut self, body: Body) -> Result<(), String> {
        let base = self.seq;
        self.seq += 1;
        let header = Header {
            version: SCHEMA_VERSION,
            kind: body.kind(),
            seq: self.seq,
            base_seq: base,
            body_len: 0,
        };
        self.mirror
            .apply(&Frame { header, body })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

type Sink = Rc<dyn Fn(u16, &str)>;
type Resolver = Rc<dyn Fn(&str) -> Option<String>>;

struct Inner {
    app_id: String,
    layout: Layout,
    carrier: Rc<dyn Carrier>,
    /// The surface stream's string table.
    strings: StringTable,
    /// What the helper holds, as far as the frames sent say.
    mirror: Mirror,
    next_seq: u64,
    /// The seq of the last frame sent (the next one's base).
    last_sent: u64,
    sources: BTreeMap<u16, Source>,
    observed: bool,
    busy: bool,
    sink: Option<Sink>,
    documents: Option<Resolver>,
    /// Invokes sent to a page and not yet answered: (request id, source).
    outstanding: VecDeque<(u64, u16)>,
    /// Results naming a page frame not sent yet (part of a change still
    /// arriving): (source, page seq, the result). They go once it is sent.
    waiting: Vec<(u16, u64, pb::InvokeResult)>,
}

/// Something that reached the surface from its carrier, handled once the
/// surface is free (a carrier may call back while the surface is busy).
enum Queued {
    Invoke(pb::Invoke),
    Observed(bool),
}

/// The host side of one surface's PAP tree: one window of an app (one page,
/// or Office's window and its tabs) or one shell surface.
pub struct PapSurface {
    inner: Rc<RefCell<Inner>>,
    queue: Rc<RefCell<VecDeque<Queued>>>,
}

impl PapSurface {
    /// A surface with one page.
    pub fn new(app_id: &str, carrier: Rc<dyn Carrier>) -> PapSurface {
        PapSurface::with_layout(app_id, carrier, Layout::Single)
    }

    /// Office's surface: the window's page (source 0) and up to `tabs` tabs
    /// (sources 1..=tabs), each tab's tree under a `Tab` node.
    pub fn with_tabs(app_id: &str, carrier: Rc<dyn Carrier>, tabs: u8) -> PapSurface {
        PapSurface::with_layout(app_id, carrier, Layout::Tabs { tabs })
    }

    fn with_layout(app_id: &str, carrier: Rc<dyn Carrier>, layout: Layout) -> PapSurface {
        let inner = Rc::new(RefCell::new(Inner {
            app_id: app_id.to_owned(),
            layout,
            carrier: carrier.clone(),
            strings: StringTable::default(),
            mirror: Mirror::new(),
            next_seq: 1,
            last_sent: 0,
            sources: BTreeMap::new(),
            observed: false,
            busy: false,
            sink: None,
            documents: None,
            outstanding: VecDeque::new(),
            waiting: Vec::new(),
        }));
        let queue: Rc<RefCell<VecDeque<Queued>>> = Rc::default();
        let hook = |inner: Weak<RefCell<Inner>>, queue: Weak<RefCell<VecDeque<Queued>>>| {
            move |q: Queued| {
                let (Some(inner), Some(queue)) = (inner.upgrade(), queue.upgrade()) else {
                    return;
                };
                queue.borrow_mut().push_back(q);
                drain(&inner, &queue);
            }
        };
        let on = hook(Rc::downgrade(&inner), Rc::downgrade(&queue));
        carrier.on_invoke(Box::new(move |inv| on(Queued::Invoke(inv))));
        let on = hook(Rc::downgrade(&inner), Rc::downgrade(&queue));
        carrier.on_observed(Box::new(move |b| on(Queued::Observed(b))));
        PapSurface { inner, queue }
    }

    /// Numbers the surface's frames from `seq` (default 1).
    pub fn first_seq(self, seq: u64) -> PapSurface {
        self.inner.borrow_mut().next_seq = seq.max(1);
        self
    }

    /// Where events for a page go: `f(source, event JSON)`.
    pub fn set_page_sink(&self, f: impl Fn(u16, &str) + 'static) {
        self.inner.borrow_mut().sink = Some(Rc::new(f));
    }

    /// How a page's document tokens become paths. Without one, or for a
    /// token it doesn't know, the document is left out.
    pub fn set_documents(&self, f: impl Fn(&str) -> Option<String> + 'static) {
        self.inner.borrow_mut().documents = Some(Rc::new(f));
    }

    /// Whether anyone observes the tree now.
    pub fn observed(&self) -> bool {
        self.inner.borrow().observed
    }

    /// Tells every open page whether its tree is observed.
    pub fn set_observed(&self, on: bool) {
        self.run(|i| i.set_observed(on));
    }

    /// The page (re)starts its tree (`pap_open`); returns whether it is
    /// observed now.
    pub fn page_open(&mut self) -> bool {
        self.source_open(0).unwrap_or(false)
    }

    /// Source `source` (re)starts its tree. What the surface had from it
    /// stays until its next snapshot replaces it.
    pub fn source_open(&mut self, source: u16) -> Result<bool, AppError> {
        self.run(|i| {
            i.check_source(source)?;
            let old = i.sources.remove(&source).unwrap_or_default();
            i.sources.insert(
                source,
                Source {
                    root: old.root,
                    documents: old.documents,
                    ..Source::default()
                },
            );
            // What it said before it started over is all it will show.
            i.release_waiting(source);
            Ok(i.observed)
        })
    }

    /// Source `source` is gone (an Office tab closed): its tree leaves the
    /// surface, and its unanswered invokes are forgotten.
    pub fn source_close(&mut self, source: u16) {
        self.run(|i| i.close(source));
    }

    /// One frame from the page.
    pub fn page_frame(&mut self, f: PapPageFrame) -> Result<(), AppError> {
        self.source_frame(0, f)
    }

    /// One frame from source `source`.
    pub fn source_frame(&mut self, source: u16, f: PapPageFrame) -> Result<(), AppError> {
        self.run(|i| {
            i.check_source(source)?;
            i.frame(source, f).map_err(AppError::Malformed)
        })
    }

    /// The page's answer to an invoke.
    pub fn page_result(&mut self, r: PapPageResult) {
        self.source_result(0, r);
    }

    /// Source `source`'s answer to an invoke. An answer to an invoke that
    /// source was not sent, or was answered already, is dropped.
    pub fn source_result(&mut self, source: u16, r: PapPageResult) {
        self.run(|i| i.result(source, r));
    }

    fn run<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        let r = f(&mut self.inner.borrow_mut());
        drain(&self.inner, &self.queue);
        r
    }
}

/// Handles what the carrier queued, unless the surface is busy (then the
/// call that holds it drains the queue when it is done).
fn drain(inner: &Rc<RefCell<Inner>>, queue: &Rc<RefCell<VecDeque<Queued>>>) {
    loop {
        let Ok(mut i) = inner.try_borrow_mut() else {
            return;
        };
        let Some(q) = queue.borrow_mut().pop_front() else {
            return;
        };
        match q {
            Queued::Invoke(inv) => i.invoke(inv),
            Queued::Observed(on) => i.set_observed(on),
        }
    }
}

impl Inner {
    fn check_source(&self, source: u16) -> Result<(), AppError> {
        if source < self.layout.sources() {
            Ok(())
        } else {
            Err(AppError::Malformed("no such source".into()))
        }
    }

    fn emit_page_event(&self, source: u16, json: &str) {
        if let Some(sink) = &self.sink {
            sink(source, json);
        }
    }

    fn set_observed(&mut self, on: bool) {
        self.observed = on;
        let event = pap_observed_event(on);
        for &source in self.sources.keys() {
            self.emit_page_event(source, &event);
        }
    }

    // ---- frames -------------------------------------------------------------

    /// Takes one page frame. An error refuses it: the source is then broken
    /// until it opens again, and nothing of the frame was sent.
    fn frame(&mut self, source: u16, f: PapPageFrame) -> Result<(), String> {
        let src = self.sources.entry(source).or_default();
        let seq = f.seq();
        let next = seq == src.last.wrapping_add(1);
        let held = !src.held.is_empty();
        let order = match (src.phase, &f) {
            (Phase::Broken, _) => return Ok(()),
            // A snapshot may start at any seq: the page reloaded, or starts
            // over.
            (Phase::Fresh, PapPageFrame::Snapshot(_))
            | (Phase::Live, PapPageFrame::Snapshot(_)) => {
                src.held.clear();
                src.held_cost = 0;
                src.scratch = Some(Scratch::new());
                src.phase = Phase::InSnapshot;
                Ok(())
            }
            (Phase::Fresh, _) => Err("no snapshot yet".to_owned()),
            (Phase::InSnapshot, PapPageFrame::Snapshot(_) | PapPageFrame::TextDelta(_)) if next => {
                Ok(())
            }
            // Inside a split change only its diff frames may come.
            (Phase::Live, PapPageFrame::Diff(_)) if next => Ok(()),
            (Phase::Live, _) if next && !held => Ok(()),
            _ => Err(format!("frame {seq} out of order")),
        };
        if order.is_ok() {
            src.last = seq;
        }
        let result = order.and_then(|()| match f {
            PapPageFrame::Snapshot(s) => self.snapshot_part(source, s),
            PapPageFrame::TextDelta(d) if self.in_snapshot(source) => self.scratch_delta(source, d),
            PapPageFrame::TextDelta(d) => self.text_delta(source, d),
            PapPageFrame::Diff(d) => self.diff(source, d),
            PapPageFrame::Settle(s) => self.settle(source, s.seq, s.busy),
            PapPageFrame::Activated(a) => {
                let node = self.layout.node_out(source, a.node)?;
                self.send_one(
                    source,
                    &[a.seq],
                    Body::Activated(pb::Activated {
                        node,
                        by_user: a.by_user,
                    }),
                )
            }
        });
        if let Err(why) = &result {
            eprintln!("pap: {} refused a frame: {why}", self.app_id);
            let src = self.source_mut(source);
            src.phase = Phase::Broken;
            src.scratch = None;
            src.held.clear();
            src.held_cost = 0;
        }
        self.release_waiting(source);
        result
    }

    fn in_snapshot(&self, source: u16) -> bool {
        self.sources
            .get(&source)
            .is_some_and(|s| s.phase == Phase::InSnapshot)
    }

    fn source_mut(&mut self, source: u16) -> &mut Source {
        self.sources.entry(source).or_default()
    }

    fn snapshot_part(&mut self, source: u16, s: PapSnapshotFrame) -> Result<(), String> {
        let layout = self.layout;
        let resolver = self.documents.clone();
        let src = self.source_mut(source);
        let Some(scratch) = src.scratch.as_mut() else {
            return Err("no snapshot in progress".into());
        };
        scratch.seqs.push(s.seq);
        let nodes = s
            .nodes
            .iter()
            .map(|n| node_pb(n, layout, source, &mut scratch.strings))
            .collect::<Result<Vec<_>, _>>()?;
        let actions = s
            .actions
            .iter()
            .flatten()
            .map(|a| action_pb(a, layout, source, &mut scratch.strings))
            .collect::<Result<Vec<_>, _>>()?;
        for token in s.documents.iter().flatten() {
            if let Some(path) = resolver.as_ref().and_then(|r| r(token))
                && scratch.documents.len() < MAX_PAP_DOCUMENTS
                && path.len() <= MAX_STRING_BYTES
            {
                scratch.documents.push(path);
            }
        }
        let body = Body::Snapshot(pb::Snapshot {
            root: layout.node_out(source, s.root)?,
            nodes,
            focus: s.focus.map(|f| layout.focus_out(source, f)).transpose()?,
            new_strings: scratch.strings.take_new(),
            actions,
            more: s.more,
            documents: Vec::new(),
        });
        scratch.apply(body)?;
        if s.more {
            return Ok(());
        }
        let Some(scratch) = src.scratch.take() else {
            return Err("no snapshot in progress".into());
        };
        self.rebuild(source, Some(scratch))
    }

    fn scratch_delta(
        &mut self,
        source: u16,
        d: pikko_app_bridge::PapTextDeltaFrame,
    ) -> Result<(), String> {
        let node = self.layout.node_out(source, d.node)?;
        let Some(scratch) = self.source_mut(source).scratch.as_mut() else {
            return Err("no snapshot in progress".into());
        };
        scratch.seqs.push(d.seq);
        scratch.apply(Body::TextDelta(pb::TextDelta {
            node,
            start: d.start,
            delete_len: d.delete_len,
            insert: d.insert,
        }))
    }

    /// The surface's tree with source `source`'s subtree replaced by
    /// `scratch`'s tree (or removed, for `None`), sent as a fresh snapshot.
    fn rebuild(&mut self, source: u16, scratch: Option<Scratch>) -> Result<(), String> {
        let layout = self.layout;
        let new_root = scratch.as_ref().map(|s| s.mirror.root_id());
        let live = |sources: &BTreeMap<u16, Source>, s: u16| {
            if s == source {
                new_root
            } else {
                sources.get(&s).and_then(|x| x.root)
            }
        };
        // Other sources' nodes as the helper has them now.
        let mut nodes: Vec<Node> = match layout {
            Layout::Single => Vec::new(),
            Layout::Tabs { .. } => self
                .mirror
                .iter()
                .filter(|n| {
                    layout
                        .source_of_node(n.id)
                        .is_some_and(|s| s != source && live(&self.sources, s).is_some())
                })
                .cloned()
                .collect(),
        };
        let mut actions: Vec<Action> = Vec::new();
        if let Some(s) = &scratch {
            nodes.extend(s.mirror.iter().cloned());
            actions.extend(s.mirror.actions().iter().cloned());
        }
        actions.extend(
            self.mirror
                .actions()
                .iter()
                .filter(|a| {
                    layout.merged()
                        && layout
                            .source_of_action(a.index)
                            .is_none_or(|s| s != source && live(&self.sources, s).is_some())
                })
                .cloned(),
        );
        let new_focus = scratch.as_ref().and_then(|s| s.mirror.focus());
        let old_focus = self
            .mirror
            .focus()
            .filter(|&f| layout.merged() && layout.source_of_node(f).is_some_and(|s| s != source));
        let root = match layout {
            Layout::Single => new_root.unwrap_or(0),
            Layout::Tabs { .. } => {
                let mut children = Vec::new();
                for s in 0..layout.sources() {
                    let Some(r) = live(&self.sources, s) else {
                        continue;
                    };
                    if s == 0 {
                        children.push(r);
                        continue;
                    }
                    let mut tab = Node::new(layout.tab_node(s), Role::Tab);
                    tab.key = Some(format!("tab.{}", s - 1));
                    tab.name = nodes
                        .iter()
                        .find(|n| n.id == r)
                        .map(|n| n.name.clone())
                        .unwrap_or_default();
                    tab.children = vec![r];
                    children.push(tab.id);
                    nodes.push(tab);
                }
                let mut top = Node::new(MERGED_ROOT, Role::GenericContainer);
                top.children = children;
                nodes.push(top);
                MERGED_ROOT
            }
        };
        let mut documents: Vec<String> = Vec::new();
        for (&s, src) in &self.sources {
            if s != source && layout.merged() && src.root.is_some() {
                documents.extend(src.documents.iter().cloned());
            }
        }
        if let Some(sc) = &scratch {
            documents.extend(sc.documents.iter().cloned());
        }
        let mut tree = Mirror::from_tree(0, root, nodes, new_focus.or(old_focus));
        tree.set_actions(actions);
        tree.set_documents(documents);
        let mut strings = StringTable::default();
        let bodies = tree.to_snapshot(&mut strings);
        let mut fresh = Mirror::new();
        let last = self.send_checked(bodies, Some(&mut fresh))?;
        self.mirror = fresh;
        self.strings = strings;
        let src = self.source_mut(source);
        match scratch {
            Some(sc) => {
                src.root = new_root;
                src.documents = sc.documents;
                src.phase = Phase::Live;
                for p in sc.seqs {
                    remember(src, p, last);
                }
            }
            None => {
                src.root = None;
                src.documents.clear();
            }
        }
        Ok(())
    }

    fn diff(&mut self, source: u16, d: PapDiffFrame) -> Result<(), String> {
        let src = self.source_mut(source);
        let more = d.more;
        src.held_cost += held_cost(&d);
        src.held.push(d);
        if more {
            if src.held.len() > MAX_HELD_FRAMES || src.held_cost > MAX_HELD_BYTES {
                return Err("a split change too long".into());
            }
            return Ok(());
        }
        src.held_cost = 0;
        let batch = std::mem::take(&mut src.held);
        let seqs: Vec<u64> = batch.iter().map(|d| d.seq).collect();
        let layout = self.layout;
        let mut bodies = Vec::new();
        let mut secrecy: BTreeMap<u64, Secrecy> = BTreeMap::new();
        let mut converted = Vec::new();
        for d in &batch {
            let parts = match diff_parts(d, layout, source, &mut self.strings) {
                Ok(p) => p,
                Err(e) => return Err(self.recover(e)),
            };
            converted.push((parts, d.focus));
        }
        let new_strings = self.strings.take_new();
        let mut strings = Some(new_strings);
        // A node secure anywhere in the change is secure in all of it: a value
        // in one part must not leave because a later part marks the node
        // secure.
        let mut ever_secure = BTreeSet::new();
        for (parts, _) in &converted {
            for u in &parts.upserts {
                let before = secrecy
                    .get(&u.id)
                    .copied()
                    .or_else(|| self.secrecy_of(u.id));
                let after = before.unwrap_or_default().after(u);
                if before.is_some_and(Secrecy::secure) || after.secure() {
                    ever_secure.insert(u.id);
                }
                secrecy.insert(u.id, after);
            }
        }
        secrecy.clear();
        // The source's root, whose name its Tab node shows (Office).
        let tab = match layout {
            Layout::Tabs { .. } if source > 0 => self
                .sources
                .get(&source)
                .and_then(|s| s.root)
                .filter(|_| self.mirror.node(layout.tab_node(source)).is_some()),
            _ => None,
        };
        for (mut parts, focus) in converted {
            let mut renamed = None;
            for u in &mut parts.upserts {
                let before = secrecy
                    .get(&u.id)
                    .copied()
                    .or_else(|| self.secrecy_of(u.id));
                secrecy.insert(u.id, drop_secrets(u, before));
                if ever_secure.contains(&u.id) {
                    if u.value.is_some() {
                        u.value = Some(pb::Value { kind: None });
                    }
                    if u.text.is_some() {
                        u.text = Some(pb::TextInfo::default());
                    }
                }
                if Some(u.id) == tab && u.name_ref.is_some() {
                    renamed = u.name_ref;
                }
            }
            if let Some(name_ref) = renamed {
                parts.upserts.push(pb::Node {
                    id: layout.tab_node(source),
                    name_ref: Some(name_ref),
                    ..pb::Node::default()
                });
            }
            let focus = match focus {
                Some(0) => {
                    // Nothing focused in this source: only clears a focus
                    // that is the source's own.
                    let owned = self
                        .mirror
                        .focus()
                        .is_none_or(|f| layout.source_of_node(f) == Some(source));
                    owned.then_some(0)
                }
                Some(f) => Some(match layout.node_out(source, f) {
                    Ok(f) => f,
                    Err(e) => return Err(self.recover(e)),
                }),
                None => None,
            };
            let cut = cut_diff(
                parts.upserts,
                parts.removed,
                focus,
                parts.actions,
                strings.take().unwrap_or_default(),
            );
            match cut {
                Ok(c) => bodies.extend(c.into_iter().map(Body::Diff)),
                Err(e) => return Err(self.recover(e)),
            }
        }
        if let Some(Body::Diff(last)) = bodies.last_mut() {
            last.more = false;
        }
        match self.send_checked(bodies, None) {
            Ok(last) => {
                let src = self.source_mut(source);
                for p in seqs {
                    remember(src, p, last);
                }
                Ok(())
            }
            Err(e) => Err(self.recover(e)),
        }
    }

    /// How secure the helper's copy of node `id` is, if it has one.
    fn secrecy_of(&self, id: u64) -> Option<Secrecy> {
        self.mirror.node(id).map(|n| Secrecy {
            bit: n.states.contains(pap_tree::States::SECURE),
            password: n.role == Role::PasswordInput,
        })
    }

    fn text_delta(
        &mut self,
        source: u16,
        d: pikko_app_bridge::PapTextDeltaFrame,
    ) -> Result<(), String> {
        let node = self.layout.node_out(source, d.node)?;
        // Typing into a secure node: nothing of it leaves.
        if self.mirror.node(node).is_some_and(Node::is_secure) {
            let last = self.last_sent;
            remember(self.source_mut(source), d.seq, last);
            return Ok(());
        }
        self.send_one(
            source,
            &[d.seq],
            Body::TextDelta(pb::TextDelta {
                node,
                start: d.start,
                delete_len: d.delete_len,
                insert: d.insert,
            }),
        )
        .map_err(|e| self.recover(e))
    }

    fn settle(&mut self, source: u16, seq: u64, busy: bool) -> Result<(), String> {
        self.source_mut(source).busy = busy;
        let any = self.sources.values().any(|s| s.busy);
        if any == self.busy {
            let last = self.last_sent;
            remember(self.source_mut(source), seq, last);
            return Ok(());
        }
        self.busy = any;
        self.send_one(source, &[seq], Body::Settle(pb::Settle { busy: any }))
    }

    fn send_one(&mut self, source: u16, seqs: &[u64], body: Body) -> Result<(), String> {
        let last = self.send_checked(vec![body], None)?;
        let src = self.source_mut(source);
        for &p in seqs {
            remember(src, p, last);
        }
        Ok(())
    }

    /// Encodes `bodies` as the stream's next frames, applies each to the
    /// surface's mirror (or, for a snapshot, to `fresh`), and sends them only
    /// if every one applied. Returns the last frame's seq.
    fn send_checked(
        &mut self,
        bodies: Vec<Body>,
        mut fresh: Option<&mut Mirror>,
    ) -> Result<u64, String> {
        let mut base = if fresh.is_some() { 0 } else { self.last_sent };
        let mut out = Vec::with_capacity(bodies.len());
        for body in bodies {
            let seq = self.next_seq;
            self.next_seq += 1;
            let bytes = encode_frame(seq, base, &body);
            if bytes.len() - HEADER_LEN > MAX_PART_BYTES {
                return Err("a frame too big".into());
            }
            let frame = decode_frame(&bytes, MAX_PART_BYTES).map_err(|e| e.to_string())?;
            let mirror = match fresh.as_deref_mut() {
                Some(m) => m,
                None => &mut self.mirror,
            };
            mirror.apply(&frame).map_err(|e| e.to_string())?;
            out.push(bytes);
            base = seq;
        }
        for bytes in out {
            self.carrier.send(bytes);
        }
        self.last_sent = base;
        Ok(base)
    }

    /// After a frame failed part way: strings may have been interned for
    /// frames never sent, and the mirror may want a snapshot. Resend the last
    /// good tree with a fresh string table, so the helper and the surface
    /// agree again. Returns `why`, for the refusal.
    fn recover(&mut self, why: String) -> String {
        let mut strings = StringTable::default();
        let bodies = self.mirror.to_snapshot(&mut strings);
        let mut fresh = Mirror::new();
        match self.send_checked(bodies, Some(&mut fresh)) {
            Ok(_) => {
                self.mirror = fresh;
                self.strings = strings;
            }
            Err(_) => {
                // Nothing good to resend (no tree yet): start empty.
                self.mirror = Mirror::new();
                self.strings.clear();
            }
        }
        why
    }

    fn close(&mut self, source: u16) {
        if self.check_source(source).is_err() {
            return;
        }
        self.outstanding.retain(|&(_, s)| s != source);
        if let Some(src) = self.sources.get_mut(&source) {
            src.held.clear();
            src.phase = Phase::Broken;
        }
        self.release_waiting(source);
        let had_tree = self.sources.get(&source).is_some_and(|s| s.root.is_some());
        if had_tree
            && self.layout.merged()
            && let Err(e) = self.rebuild(source, None)
        {
            eprintln!("pap: {} could not drop a closed tab: {e}", self.app_id);
        }
        self.sources.remove(&source);
        let any = self.sources.values().any(|s| s.busy);
        if any != self.busy {
            self.busy = any;
            if let Err(e) = self.send_checked(vec![Body::Settle(pb::Settle { busy: any })], None) {
                eprintln!("pap: {} could not settle: {e}", self.app_id);
            }
        }
    }

    // ---- invokes ------------------------------------------------------------

    /// Answers an invoke itself, without the page.
    fn answer(&mut self, request_id: u64, status: pb::InvokeStatus, message: &str) {
        let body = Body::InvokeResult(pb::InvokeResult {
            request_id,
            status: status as i32,
            result_seq: 0,
            undo_token: None,
            message: Some(message.to_owned()),
        });
        if let Err(e) = self.send_checked(vec![body], None) {
            eprintln!("pap: {} could not answer an invoke: {e}", self.app_id);
        }
    }

    fn invoke(&mut self, inv: pb::Invoke) {
        let refused = pb::InvokeStatus::Refused;
        if inv.request_id == 0 || inv.request_id > MAX_PAP_REQUEST_ID {
            return self.answer(inv.request_id, refused, "Bad invoke.");
        }
        let Some((source, node, action)) = self.layout.route(inv.node, inv.action) else {
            return self.answer(inv.request_id, refused, "I can't find that on screen.");
        };
        // Only a page whose tree is out: not one that has opened again and
        // whose new snapshot has not landed.
        let live = self
            .sources
            .get(&source)
            .is_some_and(|s| s.root.is_some() && s.phase == Phase::Live);
        if !live || self.sink.is_none() {
            return self.answer(inv.request_id, refused, "I can't find that on screen.");
        }
        let Some(params) = params(&inv.params) else {
            return self.answer(inv.request_id, refused, "Bad invoke.");
        };
        if inv.change_id.len() > MAX_CHANGE_ID {
            return self.answer(inv.request_id, refused, "Bad invoke.");
        }
        let page = PapPageInvoke {
            request_id: inv.request_id,
            node,
            action,
            params,
            change_id: (!inv.change_id.is_empty()).then_some(inv.change_id),
            deadline_unix_ms: inv.deadline_unix_ms,
        };
        self.outstanding.retain(|&(r, _)| r != inv.request_id);
        self.outstanding.push_back((inv.request_id, source));
        while self.outstanding.len() > MAX_OUTSTANDING {
            // Too many at once: the oldest is answered now, never left to
            // its deadline.
            if let Some((old, _)) = self.outstanding.pop_front() {
                self.answer(old, pb::InvokeStatus::Failed, "Too many actions at once.");
            }
        }
        self.emit_page_event(source, &pap_invoke_event(&page));
    }

    fn result(&mut self, source: u16, r: PapPageResult) {
        let Some(at) = self
            .outstanding
            .iter()
            .position(|&(id, s)| id == r.request_id && s == source)
        else {
            return;
        };
        self.outstanding.remove(at);
        let (status, undo_token, message) = match r.undo_token {
            Some(t) if t.len() > MAX_UNDO_TOKEN_BYTES => (
                pb::InvokeStatus::Failed,
                None,
                Some("Undo token too long.".to_owned()),
            ),
            t => (
                status(r.status),
                t.map(String::into_bytes),
                r.message.map(|m| cut(m, MAX_PAP_RESULT_MESSAGE_BYTES)),
            ),
        };
        let result = pb::InvokeResult {
            request_id: r.request_id,
            status: status as i32,
            result_seq: 0,
            undo_token,
            message,
        };
        match self.shown_at(source, r.result_seq) {
            Some(seq) => self.send_result(result, seq),
            None if self.waiting.len() < MAX_OUTSTANDING => {
                self.waiting.push((source, r.result_seq, result));
            }
            None => {
                let seq = self.last_sent;
                self.send_result(result, seq);
            }
        }
    }

    /// The surface frame that shows page frame `page` of `source`: that
    /// frame's, or else the next one sent after it. `None` while it is part
    /// of a change or snapshot still arriving. A seq the page never sent
    /// names the latest frame it did.
    fn shown_at(&self, source: u16, page: u64) -> Option<u64> {
        if page == 0 {
            return Some(0);
        }
        let Some(src) = self.sources.get(&source) else {
            return Some(self.last_sent);
        };
        if let Some((_, &surface)) = src.seqs.range(page..).next() {
            return Some(surface);
        }
        let arriving = !src.held.is_empty() || src.phase == Phase::InSnapshot;
        if arriving && page <= src.last {
            return None;
        }
        Some(
            src.seqs
                .last_key_value()
                .map_or(self.last_sent, |(_, &s)| s),
        )
    }

    /// Sends the results waiting for `source`'s frames that are out now (or
    /// that never will be).
    fn release_waiting(&mut self, source: u16) {
        let waiting = std::mem::take(&mut self.waiting);
        for (s, page, result) in waiting {
            match (s == source).then(|| self.shown_at(s, page)).flatten() {
                Some(seq) => self.send_result(result, seq),
                None => self.waiting.push((s, page, result)),
            }
        }
    }

    fn send_result(&mut self, mut result: pb::InvokeResult, result_seq: u64) {
        result.result_seq = result_seq;
        if let Err(e) = self.send_checked(vec![Body::InvokeResult(result)], None) {
            eprintln!("pap: {} could not send a result: {e}", self.app_id);
        }
    }
}

/// `s` cut to at most `max` bytes, at a character boundary.
fn cut(mut s: String, max: usize) -> String {
    if s.len() > max {
        let mut at = max;
        while !s.is_char_boundary(at) {
            at -= 1;
        }
        s.truncate(at);
    }
    s
}

/// Page seq `page` is shown by surface frame `surface`; old entries go.
fn remember(src: &mut Source, page: u64, surface: u64) {
    src.seqs.insert(page, surface);
    while src.seqs.len() > SEQ_MAP {
        src.seqs.pop_first();
    }
}

/// An invoke's params as the page takes them, or `None` when one is not a
/// value a page can use: no value, a number that is not finite, a name used
/// twice, or too many or too long.
fn params(list: &[pb::ParamValue]) -> Option<BTreeMap<String, PapParam>> {
    use pb::param_value::Value as V;
    if list.len() > MAX_PARAMS {
        return None;
    }
    let mut out = BTreeMap::new();
    for p in list {
        if p.name.is_empty() || p.name.len() > MAX_STRING_BYTES {
            return None;
        }
        let v = match p.value.as_ref()? {
            V::Text(t) | V::FileToken(t) if t.len() <= MAX_STRING_BYTES => {
                PapParam::Text(t.clone())
            }
            V::Number(x) if x.is_finite() => PapParam::Number(*x),
            V::Flag(b) => PapParam::Flag(*b),
            _ => return None,
        };
        if out.insert(p.name.clone(), v).is_some() {
            return None;
        }
    }
    Some(out)
}
