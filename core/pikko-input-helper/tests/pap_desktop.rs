//! The merged desktop tree and `PapRead` (Task 4), on the recorded
//! practice-app trees. The helper is a binary crate, so the modules under
//! test are included from `src/` as they are; nothing here needs a bus, a
//! display or Linux.
#![allow(dead_code, unused_imports)]

#[path = "../src/logic.rs"]
mod logic;
#[path = "../src/pap/mod.rs"]
mod pap;
#[path = "support/pikko_mods.rs"]
mod pikko;
#[path = "../src/walk.rs"]
mod walk;

use std::collections::{HashMap, HashSet};

use pap::bridge::Caps;
use pap::desktop::{Desktop, PROTECTED_NAME, SYSTEM_PROMPT_NAME, View, ref_element, strings_fit};
use pap::serve::serve;
use pap_schema::{Body, Frame, MAX_STRING_TABLE_BYTES, MAX_STRINGS, StringTable, decode_frame, pb};
use pap_tree::{Mirror, Node, NodeValue, RectI, Refs, Role, Shape, States, compact_outline};
use pikko::atspi::{AtspiTree, FixtureAtspi};
use pikko::windows::CompWindow;
use pikko_agent::computer::pap::{PapRead, PapScope, PapUpdate};
use pikko_agent::computer::{Element, NeverShow, Rect};
use serde_json::{Value, json};

const SCREENS: &[Rect] = &[Rect {
    x: 0.0,
    y: 0.0,
    width: 1440.0,
    height: 900.0,
}];
const APP: &str = "org.pikkoos.CcPractice";
const KEEPASS: &str = "org.keepassxc.KeePassXC";

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/atspi/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

/// A compositor window with its client area at 100,50; `front` is its place
/// in the stacking order (0 is the front), and the front one has focus.
fn win(id: u32, pid: i32, app_id: &str, title: &str, front: u32) -> CompWindow {
    CompWindow {
        id,
        pid,
        app_id: app_id.into(),
        title: title.into(),
        rect: r(100.0, 50.0, 480.0, 360.0),
        output: "HEADLESS-1".into(),
        stacking: front,
        state: u32::from(front == 0),
    }
}

fn mail_window() -> CompWindow {
    win(1, 46, APP, "Practice Mail", 0)
}

fn keepass_window() -> CompWindow {
    let mut w = win(3, 99, KEEPASS, "KeePassXC", 1);
    w.rect = r(700.0, 100.0, 400.0, 300.0);
    w
}

fn no_scope(_: i32) -> Option<String> {
    None
}

/// What the shell's guard said, as `serve` takes it.
#[derive(Default, Clone)]
struct Guard {
    system_prompt: bool,
    protected: Vec<Rect>,
}

fn req(since: Option<u64>, scope: PapScope) -> PapRead {
    PapRead {
        since,
        scope,
        shape: Shape::default(),
    }
}

/// One `PapRead` against the tree in `json` with these windows: the answer,
/// and the reader (for the calls it recorded).
fn read_with(
    d: &mut Desktop,
    json: &str,
    windows: &[CompWindow],
    guard: &Guard,
    r: &PapRead,
) -> (PapUpdate, FixtureAtspi) {
    let reader = FixtureAtspi::from_json(json).expect("fixture");
    let mut tree = AtspiTree::new(reader, windows.to_vec());
    let never_show = NeverShow::default();
    let view = View {
        windows,
        screens: SCREENS,
        never_show: &never_show,
        scope_of: &no_scope,
        system_prompt: guard.system_prompt,
        protected: &guard.protected,
    };
    let update = serve(d, Some(&mut tree), &view, r).expect("a read");
    let reader = std::mem::take(tree.reader_mut());
    (update, reader)
}

fn read(d: &mut Desktop, json: &str, windows: &[CompWindow], r: &PapRead) -> PapUpdate {
    read_with(d, json, windows, &Guard::default(), r).0
}

fn frames(u: &PapUpdate) -> Vec<Frame> {
    u.frames
        .iter()
        .map(|f| decode_frame(f, usize::MAX).expect("a frame"))
        .collect()
}

/// The seq agentd's mirror is at after this answer.
fn last_seq(u: &PapUpdate) -> u64 {
    frames(u).last().unwrap().header.seq
}

/// agentd's side: a mirror that takes each answer as its own stream (F5).
fn apply(m: &mut Mirror, u: &PapUpdate) {
    m.clear_strings();
    for f in frames(u) {
        m.apply(&f).expect("the frame applies");
    }
}

fn mirror_of(u: &PapUpdate) -> Mirror {
    let mut m = Mirror::new();
    apply(&mut m, u);
    m
}

fn named<'a>(m: &'a Mirror, role: Role, name: &str) -> &'a Node {
    m.iter()
        .find(|n| n.role == role && n.name == name)
        .unwrap_or_else(|| panic!("no {role:?} {name:?}"))
}

fn root_children(m: &Mirror) -> Vec<&Node> {
    m.root()
        .unwrap()
        .children
        .iter()
        .map(|c| m.node(*c).unwrap())
        .collect()
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn second_read_is_a_diff_of_changed_fields() {
    let mut d = Desktop::new();
    let json = fixture("practice-mail.json");
    let first = read(&mut d, &json, &[mail_window()], &req(None, PapScope::All));
    let s1 = last_seq(&first);
    let mut m = mirror_of(&first);
    let subject = named(&m, Role::TextInput, "Subject").id;

    let changed = json.replace("\"value\": \"Hello\"", "\"value\": \"Hi there\"");
    assert_ne!(changed, json);
    let second = read(
        &mut d,
        &changed,
        &[mail_window()],
        &req(Some(s1), PapScope::All),
    );
    let fs = frames(&second);
    assert_eq!(fs.len(), 1, "one frame");
    assert_eq!(fs[0].header.base_seq, s1);
    let Body::Diff(diff) = &fs[0].body else {
        panic!("not a diff: {:?}", fs[0].body);
    };
    assert_eq!(
        diff.upserts,
        vec![pb::Node {
            id: subject,
            value: Some(pb::Value {
                kind: Some(pb::value::Kind::Text("Hi there".into())),
            }),
            ..pb::Node::default()
        }],
        "one upsert with the id and the value"
    );
    assert!(diff.removed.is_empty() && diff.focus.is_none() && !diff.more);

    apply(&mut m, &second);
    assert_eq!(
        m.node(subject).unwrap().value,
        Some(NodeValue::Text("Hi there".into()))
    );
    assert_eq!(m.seq(), last_seq(&second));
}

#[test]
fn unknown_since_gets_a_snapshot() {
    let mut d = Desktop::starting_at(1_000);
    let json = fixture("practice-mail.json");
    let u = read(
        &mut d,
        &json,
        &[mail_window()],
        &req(Some(999), PapScope::All),
    );
    let fs = frames(&u);
    let Body::Snapshot(first) = &fs[0].body else {
        panic!("not a snapshot: {:?}", fs[0].body);
    };
    assert_eq!(fs[0].header.base_seq, 0, "a snapshot starts over");
    assert_eq!(fs[0].header.seq, 1_000);
    let _ = first;
    for (i, f) in fs.iter().enumerate() {
        let Body::Snapshot(s) = &f.body else {
            panic!("part {i} is not a snapshot part");
        };
        assert_eq!(
            s.more,
            i + 1 < fs.len(),
            "only the last part has more=false"
        );
    }
    // It reads back whole.
    let m = mirror_of(&u);
    assert_eq!(m.root().unwrap().key.as_deref(), Some("desktop"));
}

#[test]
fn since_any_of_last_8_gets_a_diff() {
    let mut d = Desktop::new();
    let json = fixture("practice-mail.json");
    let mut seqs = Vec::new();
    for _ in 0..10 {
        let u = read(&mut d, &json, &[mail_window()], &req(None, PapScope::All));
        seqs.push(last_seq(&u));
    }
    let from4 = read(
        &mut d,
        &json,
        &[mail_window()],
        &req(Some(seqs[3]), PapScope::All),
    );
    let fs = frames(&from4);
    assert_eq!(fs.len(), 1);
    assert!(matches!(fs[0].body, Body::Diff(_)), "{:?}", fs[0].body);
    assert_eq!(fs[0].header.base_seq, seqs[3]);

    let from1 = read(
        &mut d,
        &json,
        &[mail_window()],
        &req(Some(seqs[0]), PapScope::All),
    );
    let fs = frames(&from1);
    assert!(matches!(fs[0].body, Body::Snapshot(_)), "{:?}", fs[0].body);
    assert_eq!(fs[0].header.base_seq, 0);
}

/// The mail page with one more button, "Archive", after "Send".
fn mail_with_archive() -> String {
    let mut v: Value = serde_json::from_str(&fixture("practice-mail.json")).unwrap();
    let panel = &mut v["apps"][0]["root"]["children"][0]["children"][0]["children"];
    panel.as_array_mut().unwrap().push(json!({
        "role": "push button",
        "name": "Archive",
        "states": ["focusable", "sensitive", "showing", "visible"],
        "extents": {"x": 16, "y": 184, "width": 448, "height": 34},
        "children": [],
        "actions": ["click"]
    }));
    v.to_string()
}

#[test]
fn dump_read_between_session_reads_keeps_names_right() {
    let mut d = Desktop::new();
    let json = fixture("practice-mail.json");
    let first = read(
        &mut d,
        &json,
        &[mail_window()],
        &req(None, PapScope::Focused),
    );
    let s1 = last_seq(&first);
    let at_s1 = mirror_of(&first);

    let more = mail_with_archive();
    let a = read(
        &mut d,
        &more,
        &[mail_window()],
        &req(Some(s1), PapScope::Focused),
    );
    assert!(matches!(frames(&a)[0].body, Body::Diff(_)));
    // `pikko pap dump`: a second reader, asking for a snapshot.
    let dump = read(&mut d, &more, &[mail_window()], &req(None, PapScope::All));
    assert!(matches!(frames(&dump)[0].body, Body::Snapshot(_)));
    let b = read(
        &mut d,
        &more,
        &[mail_window()],
        &req(Some(s1), PapScope::Focused),
    );
    let fb = frames(&b);
    assert_eq!(fb.len(), 1);
    let Body::Diff(diff) = &fb[0].body else {
        panic!("not a diff");
    };
    // Its refs resolve from its own new_strings alone.
    let own = diff.new_strings.len() as u32;
    for n in &diff.upserts {
        for r in [n.name_ref, n.key_ref, n.description_ref, n.role_raw_ref]
            .into_iter()
            .flatten()
        {
            assert!(r <= own, "ref {r} is past this answer's {own} strings");
        }
    }

    let names =
        |m: &Mirror| -> Vec<(u64, String)> { m.iter().map(|n| (n.id, n.name.clone())).collect() };
    let mut ma = at_s1.clone();
    apply(&mut ma, &a);
    let mut mb = at_s1.clone();
    apply(&mut mb, &b);
    assert_eq!(names(&mb), names(&ma));
    named(&mb, Role::Button, "Archive");
    named(&mb, Role::Button, "Send");
}

#[test]
fn hidden_whole_window_has_no_children_and_says_hidden() {
    let mut d = Desktop::new();
    let json = fixture("practice-mail.json");
    let u = read(
        &mut d,
        &json,
        &[mail_window(), keepass_window()],
        &req(None, PapScope::All),
    );
    let m = mirror_of(&u);
    let windows = root_children(&m);
    assert_eq!(windows.len(), 2, "front to back: mail, then KeePassXC");
    assert_eq!(windows[0].name, "Practice Mail");
    let kp = windows[1];
    assert_eq!(kp.role, Role::Window);
    assert!(kp.states.contains(States::HIDDEN));
    assert_eq!(kp.name, "");
    assert!(kp.children.is_empty());
    assert_eq!(kp.key, None, "not even the app id names it");
    assert_eq!(
        kp.bounds,
        Some(RectI {
            x: 700,
            y: 100,
            w: 400,
            h: 300
        })
    );
    let outline = compact_outline(&m, &Shape::default(), &Refs::new(&m));
    let line = format!("[#{}] window hidden", kp.id);
    assert!(outline.lines().any(|l| l.trim() == line), "{outline}");
    for f in &u.frames {
        assert!(!contains(f, b"KeePassXC") && !contains(f, b"keepassxc"));
    }
}

#[test]
fn system_prompt_hides_everything() {
    let mut d = Desktop::new();
    let guard = Guard {
        system_prompt: true,
        protected: vec![r(500.0, 400.0, 300.0, 200.0)],
    };
    let (u, reader) = read_with(
        &mut d,
        &fixture("practice-mail.json"),
        &[mail_window(), keepass_window()],
        &guard,
        &req(None, PapScope::All),
    );
    let m = mirror_of(&u);
    let kids = root_children(&m);
    assert_eq!(kids.len(), 1, "exactly one child");
    assert_eq!(kids[0].role, Role::Window);
    assert_eq!(kids[0].name, SYSTEM_PROMPT_NAME);
    assert_eq!(SYSTEM_PROMPT_NAME, "A system prompt is open");
    assert!(kids[0].children.is_empty());
    assert!(kids[0].states.contains(States::HIDDEN));
    assert_eq!(m.len(), 2, "the desktop and the prompt, nothing else");
    assert!(
        reader.raw_calls.is_empty(),
        "nothing is read while a system prompt is open"
    );
    for f in &u.frames {
        assert!(!contains(f, b"Practice Mail"));
    }
}

#[test]
fn protected_rect_is_a_named_pane_without_actions() {
    let mut d = Desktop::new();
    let guard = Guard {
        system_prompt: false,
        protected: vec![r(500.0, 400.0, 300.0, 200.0)],
    };
    let (u, _) = read_with(
        &mut d,
        &fixture("practice-mail.json"),
        &[mail_window()],
        &guard,
        &req(None, PapScope::All),
    );
    let m = mirror_of(&u);
    let kids = root_children(&m);
    assert_eq!(kids.len(), 2, "the pane, in front, then the window");
    let pane = kids[0];
    assert_eq!(pane.role, Role::Pane);
    assert_eq!(pane.name, PROTECTED_NAME);
    assert_eq!(PROTECTED_NAME, "Plutos");
    assert!(pane.actions.is_empty() && pane.children.is_empty());
    assert_eq!(
        pane.bounds,
        Some(RectI {
            x: 500,
            y: 400,
            w: 300,
            h: 200
        })
    );
    assert_eq!(kids[1].name, "Practice Mail");
}

/// The mail app and the sign-in app on one bus, two windows.
fn mail_and_login() -> String {
    let mut mail: Value = serde_json::from_str(&fixture("practice-mail.json")).unwrap();
    let login: Value = serde_json::from_str(&fixture("practice-login.json")).unwrap();
    let app = login["apps"][0].clone();
    mail["apps"].as_array_mut().unwrap().push(app);
    mail.to_string()
}

#[test]
fn focused_scope_reads_only_the_focused_window() {
    let mut d = Desktop::new();
    let other = win(2, 76, "org.example.Other", "Practice Sign in", 1);
    let (u, reader) = read_with(
        &mut d,
        &mail_and_login(),
        &[other.clone(), mail_window()],
        &Guard::default(),
        &req(None, PapScope::Focused),
    );
    let m = mirror_of(&u);
    let kids = root_children(&m);
    assert_eq!(kids.len(), 1);
    assert_eq!(kids[0].name, "Practice Mail");
    assert_eq!(
        kids[0].key.as_deref(),
        Some("window.org.pikkoos.CcPractice")
    );
    let other_bus = |b: &str| b == ":fixture.1";
    assert!(
        reader.raw_calls.iter().all(|n| !other_bus(&n.bus)),
        "the other window was read: {:?}",
        reader.raw_calls
    );
    assert!(reader.detail_calls.iter().all(|(_, n)| !other_bus(&n.bus)));

    // With every window, both are there, front to back.
    let (u, _) = read_with(
        &mut d,
        &mail_and_login(),
        &[other, mail_window()],
        &Guard::default(),
        &req(None, PapScope::All),
    );
    let m = mirror_of(&u);
    let names: Vec<&str> = root_children(&m).iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["Practice Mail", "Practice Sign in"]);
}

#[test]
fn app_scope_reads_that_apps_windows() {
    let mut d = Desktop::new();
    let other = win(2, 76, "org.example.Other", "Practice Sign in", 1);
    let (u, reader) = read_with(
        &mut d,
        &mail_and_login(),
        &[mail_window(), other],
        &Guard::default(),
        &req(None, PapScope::App("org.example.Other".into())),
    );
    let m = mirror_of(&u);
    let names: Vec<&str> = root_children(&m).iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["Practice Sign in"]);
    assert!(reader.raw_calls.iter().all(|n| n.bus != ":fixture.0"));
}

#[test]
fn window_and_child_bounds_are_screen_points() {
    let mut d = Desktop::new();
    let u = read(
        &mut d,
        &fixture("practice-mail.json"),
        &[mail_window()],
        &req(None, PapScope::All),
    );
    let m = mirror_of(&u);
    let root = m.root().unwrap();
    assert_eq!(
        (root.role, root.key.as_deref()),
        (Role::Desktop, Some("desktop"))
    );
    let w = root_children(&m)[0];
    assert_eq!(
        w.bounds,
        Some(RectI {
            x: 100,
            y: 50,
            w: 480,
            h: 360
        })
    );
    // "To" is at 16,16 inside the window.
    assert_eq!(
        named(&m, Role::TextInput, "To").bounds,
        Some(RectI {
            x: 116,
            y: 66,
            w: 448,
            h: 34
        })
    );
    // The focus is the focused field.
    assert_eq!(m.focus(), Some(named(&m, Role::TextInput, "To").id));
}

#[test]
fn ref_names_a_node_by_id_or_unique_key() {
    let mut d = Desktop::new();
    let u = read(
        &mut d,
        &fixture("practice-mail.json"),
        &[mail_window(), keepass_window()],
        &req(None, PapScope::All),
    );
    let m = mirror_of(&u);
    let send = named(&m, Role::Button, "Send");
    let by_id = ref_element(&m, &format!("#{}", send.id)).unwrap();
    let by_key = ref_element(&m, "send-btn").unwrap();
    assert_eq!(by_id.frame, by_key.frame);
    // Send is at 16,142 (448 by 34) inside the window at 100,50.
    assert_eq!(by_id.frame, r(116.0, 192.0, 448.0, 34.0));
    assert!(!by_id.secure);
    assert_eq!(by_id.app_bundle, APP);
    assert_eq!(by_id.window_title, "Practice Mail");
    // The hidden window is secure, and carries no title.
    let kp = root_children(&m)[1].id;
    let hidden = ref_element(&m, &format!("#{kp}")).unwrap();
    assert!(hidden.secure);
    assert_eq!(hidden.window_title, "");
    assert!(ref_element(&m, "#999999").is_none());
    assert!(ref_element(&m, "no-such-key").is_none());
}

#[test]
fn viewport_only_leaves_out_offscreen_nodes_and_counts_them() {
    let mut v: Value = serde_json::from_str(&fixture("practice-mail.json")).unwrap();
    // "Body" moves below the window: off screen.
    let body = &mut v["apps"][0]["root"]["children"][0]["children"][0]["children"][2];
    assert_eq!(body["name"], "Body");
    body["extents"] = json!({"x": 16, "y": 900, "width": 448, "height": 34});
    let json = v.to_string();
    let mut d = Desktop::new();
    let all = mirror_of(&read(
        &mut d,
        &json,
        &[mail_window()],
        &req(None, PapScope::All),
    ));
    assert!(
        named(&all, Role::TextInput, "Body")
            .states
            .contains(States::OFFSCREEN)
    );
    // Its centre isn't on screen: a ref to it finds nothing to click.
    let body = named(&all, Role::TextInput, "Body").id;
    assert!(ref_element(&all, &format!("#{body}")).is_none());
    let to = named(&all, Role::TextInput, "To").id;
    assert!(ref_element(&all, &format!("#{to}")).is_some());
    let mut r = req(None, PapScope::All);
    r.shape.viewport_only = true;
    let seen = mirror_of(&read(&mut d, &json, &[mail_window()], &r));
    assert!(seen.iter().all(|n| n.name != "Body"));
    let panel = seen
        .iter()
        .find(|n| {
            n.children
                .iter()
                .any(|c| seen.node(*c).unwrap().name == "To")
        })
        .unwrap();
    assert_eq!(panel.row_count, Some(4), "the cut is marked");
}

#[test]
fn seqs_start_somewhere_new_each_boot() {
    // A helper started again must not reuse the last one's seqs, or agentd
    // could take a diff against the wrong tree.
    let json = fixture("practice-mail.json");
    let a = last_seq(&read(
        &mut Desktop::new(),
        &json,
        &[mail_window()],
        &req(None, PapScope::All),
    ));
    let b = last_seq(&read(
        &mut Desktop::new(),
        &json,
        &[mail_window()],
        &req(None, PapScope::All),
    ));
    assert_ne!(a, b);
    assert!(a > 1 && b > 1);
}

/// A made-up window whose `n` nodes each carry 4 distinct strings of about
/// `len` bytes (name, description, key and raw role), in panels of 1,000
/// (one node's child list must fit a frame part).
fn many_strings(n: usize, len: usize) -> String {
    let pad = "x".repeat(len.saturating_sub(12));
    let kids: Vec<Value> = (0..n)
        .map(|i| {
            json!({
                "role": format!("odd role {i} {pad}"),
                "name": format!("name {i} {pad}"),
                "description": format!("about {i} {pad}"),
                "accessible_id": format!("key-{i}-{pad}"),
                "states": ["sensitive", "showing", "visible"],
                "extents": {"x": 1, "y": 1, "width": 10, "height": 10},
                "children": []
            })
        })
        .collect();
    let panels: Vec<Value> = kids
        .chunks(1_000)
        .map(|c| {
            json!({
                "role": "panel", "name": "",
                "states": ["sensitive", "showing", "visible"],
                "extents": {"x": 0, "y": 0, "width": 480, "height": 360},
                "children": c
            })
        })
        .collect();
    json!({"apps": [{"name": "big", "pid": 46, "root": {
        "role": "application", "name": "big", "children": [{
            "role": "frame", "name": "Practice Mail",
            "states": ["active", "sensitive", "showing", "visible"],
            "extents": {"x": 0, "y": 0, "width": 480, "height": 360},
            "children": panels
        }]
    }}]})
    .to_string()
}

/// Every name, key, description and raw role of every node arrives (F5):
/// none is lost to a full string table.
fn assert_no_string_lost(json: &str) {
    let mut d = Desktop::new();
    let windows = [mail_window(), keepass_window()];
    let never_show = NeverShow::default();
    let protected = vec![r(500.0, 400.0, 300.0, 200.0)];
    let view = View {
        windows: &windows,
        screens: SCREENS,
        never_show: &never_show,
        scope_of: &no_scope,
        system_prompt: false,
        protected: &protected,
    };
    let tree = || {
        AtspiTree::new(
            FixtureAtspi::from_json(json).expect("fixture"),
            windows.to_vec(),
        )
    };
    let u = serve(&mut d, Some(&mut tree()), &view, &req(None, PapScope::All)).unwrap();
    let got = mirror_of(&u);
    // The same read again: the helper's own tree, with the same ids.
    let want = d
        .build(Some(&mut tree()), &view, &PapScope::All, &Shape::default())
        .mirror;
    assert!(
        want.len() > 1_000,
        "the window was read: {} nodes",
        want.len()
    );
    assert!(
        strings_fit(&want),
        "the caps keep a response's strings in the table"
    );
    let fields = |n: &Node| {
        (
            n.id,
            n.name.clone(),
            n.description.clone(),
            n.key.clone(),
            n.role_raw.clone(),
        )
    };
    let want: Vec<_> = want.iter().map(fields).collect();
    let got: Vec<_> = got.iter().map(fields).collect();
    assert_eq!(got.len(), want.len());
    assert!(got == want, "a string was lost on the way");
}

#[test]
fn a_full_response_never_loses_a_string_by_count() {
    // 4 distinct strings a node: past MAX_STRINGS before the walker's budget.
    let n = MAX_STRINGS / 4 + 500;
    assert_no_string_lost(&many_strings(n, 16));
}

#[test]
fn a_full_response_never_loses_a_string_by_bytes() {
    // About 9 MiB of distinct strings: past the table's byte limit.
    let n = 9 * 1024 * 1024 / (4 * 160);
    assert!(n * 4 < MAX_STRINGS);
    assert_no_string_lost(&many_strings(n, 160));
}

#[test]
fn strings_fit_counts_distinct_strings_and_bytes() {
    let nodes = |count: usize, len: usize| -> Mirror {
        let pad = "y".repeat(len);
        let mut all = vec![Node {
            children: (2..count as u64 + 2).collect(),
            ..Node::new(1, Role::Desktop)
        }];
        for i in 0..count {
            all.push(Node {
                name: format!("{i} {pad}"),
                ..Node::new(i as u64 + 2, Role::Label)
            });
        }
        Mirror::from_tree(0, 1, all, None)
    };
    assert!(strings_fit(&nodes(10, 4)));
    assert!(!strings_fit(&nodes(MAX_STRINGS + 1, 0)));
    let big = MAX_STRING_TABLE_BYTES / 4000 + 1;
    assert!(!strings_fit(&nodes(big, 4000)));
}

/// The mail page in two apps: the practice app (window 1, in front) and a
/// second copy (pid 47, window 2 at 700,100, behind it). Both have a Send
/// button keyed "send-btn".
fn two_mails() -> String {
    let mut v: Value = serde_json::from_str(&fixture("practice-mail.json")).unwrap();
    let mut second = v["apps"][0].clone();
    second["pid"] = json!(47);
    v["apps"].as_array_mut().unwrap().push(second);
    v.to_string()
}

fn back_mail() -> CompWindow {
    let mut w = win(2, 47, "org.example.Mail2", "Practice Mail", 1);
    w.rect = r(700.0, 100.0, 480.0, 360.0);
    w
}

/// What `perform` asks: the element a ref names now, for a model that saw
/// the tree of seq `seen`.
fn ref_now(
    d: &mut Desktop,
    json: &str,
    windows: &[CompWindow],
    r: &str,
    seen: Option<u64>,
) -> Option<Element> {
    let mut tree = AtspiTree::new(FixtureAtspi::from_json(json).unwrap(), windows.to_vec());
    let never_show = NeverShow::default();
    let view = View {
        windows,
        screens: SCREENS,
        never_show: &never_show,
        scope_of: &no_scope,
        system_prompt: false,
        protected: &[],
    };
    d.ref_now(Some(&mut tree), &view, r, seen)
}

#[test]
fn a_key_resolves_in_the_tree_the_model_saw_and_an_id_desktop_wide() {
    let mut d = Desktop::new();
    let json = two_mails();
    let windows = [mail_window(), back_mail()];
    let front = r(116.0, 192.0, 448.0, 34.0);
    let back = r(716.0, 242.0, 448.0, 34.0);
    // No tree seen: the key is in both windows, so names nothing.
    assert!(ref_now(&mut d, &json, &windows, "[send-btn]", None).is_none());

    // The model saw the whole desktop: still in both.
    let u = read(&mut d, &json, &windows, &req(None, PapScope::All));
    let all_seq = last_seq(&u);
    let all = mirror_of(&u);
    let back_send = all
        .iter()
        .find(|n| n.name == "Send" && n.bounds.is_some_and(|b| b.x == 716))
        .expect("the back window's Send")
        .id;
    assert!(ref_now(&mut d, &json, &windows, "[send-btn]", Some(all_seq)).is_none());

    // The model saw the focused window: the key names its Send.
    let focused = last_seq(&read(
        &mut d,
        &json,
        &windows,
        &req(None, PapScope::Focused),
    ));
    for k in ["send-btn", "[send-btn]"] {
        let e = ref_now(&mut d, &json, &windows, k, Some(focused)).expect(k);
        assert_eq!(e.frame, front, "{k}");
        assert!(!e.secure);
    }
    // An id names a node anywhere on the desktop, read as it is now.
    for seen in [Some(focused), None, Some(1)] {
        let e = ref_now(&mut d, &json, &windows, &format!("#{back_send}"), seen).unwrap();
        assert_eq!(e.frame, back);
        assert_eq!(e.app_bundle, "org.example.Mail2");
    }

    // The front window is now a never-show app's: the Send the model saw
    // is gone from the tree, and the window itself is refused.
    let mut hidden = mail_window();
    hidden.app_id = KEEPASS.into();
    let now = [hidden, back_mail()];
    assert!(ref_now(&mut d, &json, &now, "[send-btn]", Some(focused)).is_none());
    let seen = d.kept(focused).unwrap();
    let win1 = root_children(seen)[0].id;
    let e = ref_now(&mut d, &json, &now, &format!("#{win1}"), Some(focused)).unwrap();
    assert!(e.secure, "a hidden window is refused");
    assert_eq!(e.window_title, "");
}

/// Two reads race: the model saw window A (Focused, front), then another
/// reader was answered with window B alone. The model's key goes to A,
/// never to B.
#[test]
fn a_key_never_resolves_in_a_tree_another_reader_was_answered() {
    let mut d = Desktop::new();
    let json = two_mails();
    let windows = [mail_window(), back_mail()];
    let a = r(116.0, 192.0, 448.0, 34.0);
    let b = r(716.0, 242.0, 448.0, 34.0);
    let model_saw = last_seq(&read(
        &mut d,
        &json,
        &windows,
        &req(None, PapScope::Focused),
    ));
    // `pikko pap dump app:org.example.Mail2`: only B, where the key is
    // unique too. It is now the newest tree answered.
    let dump = read(
        &mut d,
        &json,
        &windows,
        &req(None, PapScope::App("org.example.Mail2".into())),
    );
    let dump_seq = last_seq(&dump);
    assert_eq!(root_children(&mirror_of(&dump)).len(), 1);
    assert_eq!(d.kept_seqs().last(), Some(&dump_seq));

    let e = ref_now(&mut d, &json, &windows, "[send-btn]", Some(model_saw)).unwrap();
    assert_eq!(e.frame, a, "the Send the model saw");
    assert_ne!(e.frame, b);
    // Focus moved and the model's next read is of B: then B.
    let e = ref_now(&mut d, &json, &windows, "[send-btn]", Some(dump_seq)).unwrap();
    assert_eq!(e.frame, b);
}

#[test]
fn with_an_unknown_seq_a_key_must_be_unique_on_the_desktop() {
    let mut d = Desktop::new();
    let json = two_mails();
    let windows = [mail_window(), back_mail()];
    let seq = last_seq(&read(
        &mut d,
        &json,
        &windows,
        &req(None, PapScope::Focused),
    ));
    let unknown = Some(seq + 1_000);
    assert!(d.kept(seq + 1_000).is_none());
    // In both windows: refused, whichever the model may have meant.
    assert!(ref_now(&mut d, &json, &windows, "[send-btn]", unknown).is_none());
    assert!(ref_now(&mut d, &json, &windows, "[send-btn]", None).is_none());
    // With one window, unique: found.
    let one = [mail_window()];
    let mail = fixture("practice-mail.json");
    for seen in [unknown, None] {
        let e = ref_now(&mut d, &mail, &one, "[send-btn]", seen).unwrap();
        assert_eq!(e.frame, r(116.0, 192.0, 448.0, 34.0));
    }
}

#[test]
fn a_window_that_becomes_hidden_is_a_diff_without_its_title_or_children() {
    let mut d = Desktop::new();
    let json = fixture("practice-mail.json");
    let first = read(&mut d, &json, &[mail_window()], &req(None, PapScope::All));
    let s1 = last_seq(&first);
    let mut m = mirror_of(&first);
    let window = root_children(&m)[0].id;
    assert!(!root_children(&m)[0].children.is_empty());

    // The window's title now has a never-show word in it.
    let mut private = mail_window();
    private.title = "Practice Mail - Private".into();
    let second = read(&mut d, &json, &[private], &req(Some(s1), PapScope::All));
    let fs = frames(&second);
    assert_eq!(fs.len(), 1);
    assert!(matches!(fs[0].body, Body::Diff(_)), "{:?}", fs[0].body);
    for word in [
        &b"Private"[..],
        b"Practice Mail",
        b"CcPractice",
        b"Subject",
        b"Send",
        b"Hello",
    ] {
        assert!(
            !contains(&second.frames[0], word),
            "{:?} in the diff",
            String::from_utf8_lossy(word)
        );
    }
    apply(&mut m, &second);
    let w = m.node(window).unwrap();
    assert!(w.states.contains(States::HIDDEN));
    assert!(w.children.is_empty() && w.name.is_empty() && w.key.is_none());
    assert_eq!(m.len(), 2, "the desktop and the hidden window");
}

#[test]
fn a_system_prompt_after_a_read_is_a_diff_removing_every_window() {
    let mut d = Desktop::new();
    let json = fixture("practice-mail.json");
    let windows = [mail_window(), keepass_window()];
    let first = read(&mut d, &json, &windows, &req(None, PapScope::All));
    let s1 = last_seq(&first);
    let mut m = mirror_of(&first);
    let before: Vec<u64> = root_children(&m).iter().map(|n| n.id).collect();
    assert_eq!(before.len(), 2);

    let prompt = Guard {
        system_prompt: true,
        protected: vec![],
    };
    let (second, _) = read_with(
        &mut d,
        &json,
        &windows,
        &prompt,
        &req(Some(s1), PapScope::All),
    );
    let fs = frames(&second);
    assert_eq!(fs.len(), 1);
    assert_eq!(fs[0].header.base_seq, s1);
    let Body::Diff(diff) = &fs[0].body else {
        panic!("not a diff: {:?}", fs[0].body);
    };
    for w in &before {
        assert!(diff.removed.contains(w), "window {w} is removed");
    }
    assert!(!contains(&second.frames[0], b"Practice Mail"));
    apply(&mut m, &second);
    let kids = root_children(&m);
    assert_eq!(kids.len(), 1);
    assert_eq!(kids[0].name, SYSTEM_PROMPT_NAME);
    assert_eq!(m.len(), 2, "the desktop and the prompt, nothing else");
}
