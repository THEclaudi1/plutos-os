//! Undo for named actions (Task 17a): every change gets a change id, an
//! app's undo token goes back as `<namespace>.undo`, one file copy per task
//! is the fallback, and the history says what the app calls the change.
//!
//! A test shows the session a tree (as the text loop does) and scripts the
//! model; the session keeps its changes in a real executor with a staging
//! undo store in a temporary folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use pap_schema::pb::ParamKind;
use pap_tree::{Action, Mirror, Node, ParamSpec, RectI, Risk, Role, States, UndoKind};
use pikko_agent::computer::consent::ScreenAccess;
use pikko_agent::computer::pap::undo::AppUndo;
use pikko_agent::computer::pap::{PapInvokeOutcome, PapScope};
use pikko_agent::computer::rules::{CANT_UNDO, LIMITED_UNDO, judge_pap};
use pikko_agent::computer::service::{ComputerService, HelperFactory, VisionSource};
use pikko_agent::computer::*;
use pikko_agent::ipc::{ChangeWhat, Response};
use pikko_agent::lock::LockWatch;
use pikko_agent::model::{VisionRoute, VisionSetupError};
use pikko_agent::undo::{AppUndoSlot, FallbackUndo, RoutedUndo, SnapshotKind, UndoError};
use pikko_agent::{ExecError, Executor, Policy, Registry};
use serde_json::{Value, json};
use tempfile::TempDir;

const VERB: &str = "computer__app__verb";
const ACT: &str = "computer__node__act";
const SHEETS: &str = "org.pikkoos.Sheets";
const FILES: &str = "org.pikkoos.Files";
const NOTES: &str = "org.pikkoos.Notes";
/// The tree's seq: what the helper is told the model saw.
const SEQ: u64 = 42;

fn rect(x: i32, y: i32, w: i32, h: i32) -> Option<RectI> {
    Some(RectI { x, y, w, h })
}

fn file_param(name: &str) -> ParamSpec {
    ParamSpec {
        name: name.into(),
        kind: ParamKind::FileToken as i32,
        choices: vec![],
    }
}

fn text_param(name: &str) -> ParamSpec {
    ParamSpec {
        name: name.into(),
        kind: ParamKind::String as i32,
        choices: vec![],
    }
}

fn number_param(name: &str) -> ParamSpec {
    ParamSpec {
        name: name.into(),
        kind: ParamKind::Number as i32,
        choices: vec![],
    }
}

fn verb(
    index: u32,
    id: &str,
    label: &str,
    risk: Risk,
    undo: UndoKind,
    params: Vec<ParamSpec>,
) -> Action {
    Action {
        index,
        id: id.into(),
        label: label.into(),
        params,
        risk,
        undo,
        shortcut: None,
    }
}

/// The desktop (1) with three windows:
/// - 2, Sheets: `sheet.insert_row` (change, app undo), `sheet.undo`,
///   `sheet.export_pdf` (change, files undo), and 7 "Apply", a plain button;
/// - 3, Files: `files.rename` (change, files), `files.open` (change, no
///   undo), `files.move_to_bin` (delete, files), all taking a file token;
/// - 4, Notes: `notes.new` (change, app) and `notes.undo`.
fn tree() -> Mirror {
    let window = |id, app: &str, name: &str, x, actions: Vec<u32>, children: Vec<u64>| Node {
        key: Some(format!("window.{app}")),
        name: name.into(),
        bounds: rect(x, 0, 400, 400),
        states: States::ENABLED,
        actions,
        children,
        ..Node::new(id, Role::Window)
    };
    let nodes = vec![
        Node {
            key: Some("desktop".into()),
            children: vec![2, 3, 4],
            bounds: rect(0, 0, 1440, 900),
            ..Node::new(1, Role::Desktop)
        },
        window(2, SHEETS, "Marks.xlsx", 0, vec![100, 101, 102], vec![7, 8]),
        window(3, FILES, "Search", 400, vec![110, 111, 112], vec![]),
        window(4, NOTES, "Notes", 800, vec![120, 121], vec![]),
        Node {
            key: Some("apply".into()),
            name: "Apply".into(),
            states: States::ENABLED,
            bounds: rect(10, 10, 100, 40),
            actions: vec![1],
            ..Node::new(7, Role::Button)
        },
        Node {
            name: "Save".into(),
            states: States::ENABLED,
            bounds: rect(120, 10, 100, 40),
            actions: vec![1],
            ..Node::new(8, Role::Button)
        },
    ];
    let mut m = Mirror::from_tree(SEQ, 1, nodes, Some(7));
    m.set_actions(vec![
        verb(
            100,
            "sheet.insert_row",
            "Insert row",
            Risk::Change,
            UndoKind::App,
            vec![number_param("above")],
        ),
        verb(
            101,
            "sheet.undo",
            "Undo",
            Risk::Change,
            UndoKind::None,
            vec![text_param("token")],
        ),
        verb(
            102,
            "sheet.export_pdf",
            "Export PDF",
            Risk::Change,
            UndoKind::Files,
            vec![],
        ),
        verb(
            110,
            "files.rename",
            "Rename",
            Risk::Change,
            UndoKind::Files,
            vec![file_param("file"), text_param("name")],
        ),
        verb(
            111,
            "files.open",
            "Open",
            Risk::Change,
            UndoKind::None,
            vec![file_param("file")],
        ),
        verb(
            112,
            "files.move_to_bin",
            "Move to the Bin",
            Risk::Delete,
            UndoKind::Files,
            vec![file_param("file")],
        ),
        verb(
            120,
            "notes.new",
            "New note",
            Risk::Change,
            UndoKind::App,
            vec![],
        ),
        verb(
            121,
            "notes.undo",
            "Undo in Notes",
            Risk::Change,
            UndoKind::None,
            vec![text_param("token")],
        ),
    ]);
    m
}

/// One call to the app's undo: app, namespace, window key, token.
type UndoCall = (String, String, String, Vec<u8>);

/// The app's own undo, as a test sees it: each call, and its answer.
#[derive(Default)]
struct FakeAppUndo {
    calls: Mutex<Vec<UndoCall>>,
    fail: Mutex<Option<UndoError>>,
}

#[async_trait]
impl AppUndo for FakeAppUndo {
    async fn undo(
        &self,
        app: &str,
        namespace: &str,
        window_key: &str,
        token: &[u8],
    ) -> Result<(), UndoError> {
        self.calls.lock().unwrap().push((
            app.into(),
            namespace.into(),
            window_key.into(),
            token.to_vec(),
        ));
        match &*self.fail.lock().unwrap() {
            Some(UndoError::Failed(w)) => Err(UndoError::Failed(w.clone())),
            Some(e) => Err(UndoError::Unavailable(e.to_string())),
            None => Ok(()),
        }
    }
}

struct Rig {
    helper: Arc<FakeHelper>,
    model: Arc<FakeVisionModel>,
    deps: SessionDeps,
    exec: Executor,
    slot: Arc<AppUndoSlot>,
    app: Arc<FakeAppUndo>,
    home: PathBuf,
    staging: PathBuf,
    _dir: TempDir,
}

impl Rig {
    fn file(&self, rel: &str, body: &str) -> String {
        let p = self.home.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, body).unwrap();
        p.to_string_lossy().into_owned()
    }
    fn read(&self, rel: &str) -> Option<String> {
        fs::read_to_string(self.home.join(rel)).ok()
    }
    fn screen_history(&self) -> Vec<pikko_agent::HistoryEntry> {
        self.exec
            .history()
            .into_iter()
            .filter(|h| h.what == Some(ChangeWhat::Screen))
            .collect()
    }
    /// The folders the staging area holds (task copies, one each).
    fn task_dirs(&self) -> usize {
        fs::read_dir(&self.staging).map_or(0, |rd| rd.flatten().count())
    }
}

fn rig_with(caps: Option<(u64, usize)>) -> Rig {
    let dir = TempDir::new().unwrap();
    let home = dir.path().join("home");
    let staging = dir.path().join("staging");
    fs::create_dir_all(&home).unwrap();
    // The path as the helper names it: no link on the way (macOS's /var).
    let home = home.canonicalize().unwrap();
    let mut store = FallbackUndo::new(staging.clone());
    if let Some((b, e)) = caps {
        store = store.with_task_caps(b, e);
    }
    let slot = Arc::new(AppUndoSlot::default());
    let undo = RoutedUndo::staging(Box::new(store)).with_app_undo(slot.clone());
    let exec = Executor::new(Policy::defaults(), Registry::new(), Box::new(undo));
    let app = Arc::new(FakeAppUndo::default());
    let as_dyn: Arc<dyn AppUndo> = app.clone();
    slot.set(&as_dyn);
    let helper = Arc::new(FakeHelper::new());
    helper.set_screens(vec![Rect {
        x: 0.0,
        y: 0.0,
        width: 1440.0,
        height: 900.0,
    }]);
    helper.push_step(
        vec![],
        Capture {
            png: png(),
            origin: Point { x: 0.0, y: 0.0 },
            scale: 1.0,
        },
    );
    let model = Arc::new(FakeVisionModel::new());
    let mut deps = SessionDeps::new(helper.clone(), model.clone());
    deps.clock = Arc::new(FakeClock::new());
    deps.changes = exec.screen_changes();
    Rig {
        helper,
        model,
        deps,
        exec,
        slot,
        app,
        home,
        staging,
        _dir: dir,
    }
}

fn png() -> Vec<u8> {
    let img = image::RgbaImage::from_fn(200, 150, |x, y| {
        image::Rgba([(x * 7 % 251) as u8, (y * 13 % 241) as u8, 77, 255])
    });
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn rig() -> Rig {
    rig_with(None)
}

fn session() -> Session {
    let mut s = Session::new("Tidy my marks");
    let SessionState::WaitingApproval { id, .. } = s.state().clone() else {
        panic!("a new session waits for a yes");
    };
    s.approve(id);
    s.show_tree(tree());
    s
}

async fn step(r: &Rig, s: &mut Session, tool: &str, args: Value) -> SessionState {
    r.model.push(tool, args);
    let st = s.step(&r.deps).await;
    // The text loop shows the next tree before each step; the same one here.
    s.show_tree(tree());
    st
}

fn app_verb(window: &str, verb: &str, params: Value) -> Value {
    json!({ "window": window, "verb": verb, "params": params })
}

fn done(token: Option<&[u8]>) -> Result<PapInvokeOutcome, HelperError> {
    Ok(PapInvokeOutcome::Done {
        result_seq: 0,
        undo_token: token.map(<[u8]>::to_vec),
    })
}

/// Says yes to the question the session is waiting on, then runs the step
/// that does it.
async fn say_yes(r: &Rig, s: &mut Session) -> SessionState {
    let SessionState::WaitingApproval { id, .. } = s.state().clone() else {
        panic!("not waiting: {:?}", s.state());
    };
    s.approve(id);
    let st = s.step(&r.deps).await;
    s.show_tree(tree());
    st
}

#[tokio::test]
async fn each_change_step_gets_a_change_id() {
    let r = rig();
    let marks = r.file("Marks.xlsx", "v1");
    r.helper.set_documents(2, vec![marks]);
    let mut s = session();
    r.helper.push_invoke(done(Some(b"sheet-1")));
    step(
        &r,
        &mut s,
        VERB,
        app_verb("#2", "sheet.insert_row", json!({"above": 3})),
    )
    .await;
    // A plain press is read: no change id, no history.
    step(&r, &mut s, ACT, json!({"node": "#7", "action": "press"})).await;
    r.helper.push_invoke(done(Some(b"sheet-2")));
    step(
        &r,
        &mut s,
        VERB,
        app_verb("#2", "sheet.insert_row", json!({"above": 5})),
    )
    .await;

    let inv = r.helper.invokes();
    assert_eq!(inv.len(), 3);
    let hist = r.screen_history();
    assert_eq!(hist.len(), 2, "two changes, the press isn't one");
    // The history's change id is the one the invoke carried.
    assert_eq!(hist[0].change_id, inv[0].change_id);
    assert_eq!(hist[1].change_id, inv[2].change_id);
    assert_ne!(hist[0].change_id, hist[1].change_id);
    assert!(hist.iter().all(|h| h.undo_id() == Some(h.change_id)));
    assert!(!hist.iter().any(|h| h.change_id == inv[1].change_id));
}

#[tokio::test]
async fn one_file_snapshot_per_task_not_per_step() {
    let r = rig();
    let marks = r.file("Marks.xlsx", "v1");
    r.helper.set_documents(2, vec![marks]);
    let mut s = session();
    r.helper.push_invoke(done(Some(b"sheet-1")));
    step(
        &r,
        &mut s,
        VERB,
        app_verb("#2", "sheet.insert_row", json!({"above": 3})),
    )
    .await;
    // The app saved its change; the next step must not copy it again.
    r.file("Marks.xlsx", "v2");
    r.helper.push_invoke(done(Some(b"sheet-2")));
    step(
        &r,
        &mut s,
        VERB,
        app_verb("#2", "sheet.insert_row", json!({"above": 4})),
    )
    .await;
    r.helper.push_invoke(done(None));
    step(
        &r,
        &mut s,
        VERB,
        app_verb("#2", "sheet.export_pdf", json!({})),
    )
    .await;

    let hist = r.screen_history();
    assert_eq!(hist.len(), 3);
    let copy_of = |h: &pikko_agent::HistoryEntry| {
        h.fallback
            .as_ref()
            .or(h.snapshot.as_ref())
            .filter(|s| matches!(s.kind, SnapshotKind::TaskFiles { .. }))
            .map(|s| s.id.clone())
            .expect("each step puts back from the task copy")
    };
    let ids: Vec<String> = hist.iter().map(copy_of).collect();
    assert!(ids.iter().all(|i| *i == ids[0]), "{ids:?}");
    assert_eq!(r.task_dirs(), 1, "one copy for the task");
    // The copy is from before the first step.
    let Some(SnapshotKind::TaskFiles { items, .. }) = hist[2].snapshot.as_ref().map(|s| &s.kind)
    else {
        panic!("the export puts back from the task copy");
    };
    let copy = items[0].copy.as_ref().unwrap();
    assert_eq!(fs::read_to_string(copy).unwrap(), "v1");
}

#[tokio::test]
async fn later_step_files_join_the_task_snapshot() {
    let r = rig();
    let a = r.file("Physics/A.txt", "alpha");
    let b = r.file("Chemistry/B.txt", "beta");
    // A search view: the window has nothing open; the tokens name the files.
    r.helper.set_file_token("tokA", &a);
    r.helper.set_file_token("tokB", &b);
    let mut s = session();
    let st = step(
        &r,
        &mut s,
        VERB,
        app_verb(
            "#3",
            "files.rename",
            json!({"file": "tokA", "name": "A2.txt"}),
        ),
    )
    .await;
    assert_eq!(st, SessionState::Running, "covered: no question");
    fs::rename(&a, r.home.join("Physics/A2.txt")).unwrap();
    // Step 2 changes nothing.
    step(&r, &mut s, ACT, json!({"node": "#7", "action": "press"})).await;
    // Step 3: delete always asks first.
    let st = step(
        &r,
        &mut s,
        VERB,
        app_verb("#3", "files.move_to_bin", json!({"file": "tokB"})),
    )
    .await;
    assert!(matches!(st, SessionState::WaitingApproval { .. }), "{st:?}");
    say_yes(&r, &mut s).await;
    fs::remove_file(&b).unwrap();

    let asked: Vec<Vec<String>> = r
        .helper
        .files_asked()
        .iter()
        .map(|q| q.tokens.clone())
        .collect();
    assert!(asked.contains(&vec!["tokA".to_string()]) && asked.contains(&vec!["tokB".to_string()]));
    let hist = r.screen_history();
    assert_eq!(hist.len(), 2);
    let (s1, s3) = (
        hist[0].snapshot.clone().unwrap(),
        hist[1].snapshot.clone().unwrap(),
    );
    assert_eq!(s1.id, s3.id, "one copy, one id");
    let SnapshotKind::TaskFiles { items, .. } = &s3.kind else {
        panic!("a task copy");
    };
    let held: Vec<&Path> = items.iter().map(|i| i.path.as_path()).collect();
    assert!(
        held.contains(&Path::new(&a)) && held.contains(&Path::new(&b)),
        "{held:?}"
    );
    // Undo of step 3 puts back both files as they were before the task.
    let said = r.exec.undo_change(hist[1].change_id).await.unwrap();
    assert!(said.starts_with("Put back: Move to the Bin"), "{said}");
    assert_eq!(r.read("Physics/A.txt").as_deref(), Some("alpha"));
    assert_eq!(r.read("Chemistry/B.txt").as_deref(), Some("beta"));
    assert!(
        r.read("Physics/A2.txt").is_none(),
        "the new name went to the safe folder"
    );
    // Both steps were put back by that one copy.
    assert!(r.exec.history_with_state().iter().all(|(_, can)| !can));
    assert!(matches!(
        r.exec.undo_change(hist[0].change_id).await,
        Err(ExecError::AlreadyUndone)
    ));
}

#[tokio::test]
async fn undo_sends_app_token_back() {
    let r = rig();
    let marks = r.file("Marks.xlsx", "v1");
    r.helper.set_documents(2, vec![marks]);
    let mut s = session();
    r.helper.push_invoke(done(Some(b"sheet-abc-1")));
    step(
        &r,
        &mut s,
        VERB,
        app_verb("#2", "sheet.insert_row", json!({"above": 3})),
    )
    .await;
    r.file("Marks.xlsx", "v2");
    let id = r.screen_history()[0].change_id;
    let said = r.exec.undo_change(id).await.unwrap();
    assert_eq!(said, "Put back: Insert row in Marks.xlsx");
    assert_eq!(
        *r.app.calls.lock().unwrap(),
        vec![(
            SHEETS.to_string(),
            "sheet".to_string(),
            format!("window.{SHEETS}"),
            b"sheet-abc-1".to_vec()
        )]
    );
    // The app took it back: the file copy was left alone.
    assert_eq!(r.read("Marks.xlsx").as_deref(), Some("v2"));
    assert!(matches!(
        r.exec.undo_change(id).await,
        Err(ExecError::AlreadyUndone)
    ));
}

struct On;
impl ScreenAccess for On {
    fn allowed(&self) -> bool {
        true
    }
    fn set(&self, _on: bool) -> std::io::Result<()> {
        Ok(())
    }
}
struct Unlocked;
impl LockWatch for Unlocked {
    fn locked(&self) -> bool {
        false
    }
}
struct NoVision;
#[async_trait]
impl VisionSource for NoVision {
    fn device_only(&self) -> bool {
        false
    }
    async fn cloud_route(&self) -> Result<VisionRoute, VisionSetupError> {
        Err(VisionSetupError("none".into()))
    }
}
struct Same(Arc<FakeHelper>);
impl HelperFactory for Same {
    fn start(&self) -> Result<Arc<dyn InputHelper>, String> {
        Ok(self.0.clone())
    }
}

fn frames(m: &Mirror) -> Vec<Vec<u8>> {
    let mut strings = pap_schema::StringTable::default();
    let parts = m.to_snapshot(&mut strings);
    pap_schema::encode_parts(m.seq(), &parts)
}

#[tokio::test]
async fn notes_undo_invokes_notes_undo() {
    let r = rig();
    // The real thing: the computer service, with the session's helper.
    let svc = ComputerService::new(
        Arc::new(On),
        Arc::new(Unlocked),
        r.exec.events(),
        Arc::new(NoVision),
        Arc::new(Same(r.helper.clone())),
        Arc::new(FakeClock::new()),
        Duration::from_secs(30),
    );
    let as_dyn: Arc<dyn AppUndo> = svc.clone();
    r.slot.set(&as_dyn);
    let mut s = session();
    r.helper.push_invoke(done(Some(b"notes-k3x-1")));
    step(&r, &mut s, VERB, app_verb("#4", "notes.new", json!({}))).await;
    let hist = r.screen_history();
    assert_eq!(hist[0].summary, "New note");
    // Undo reads the Notes window and asks it, by name, with the token.
    r.helper.push_pap(frames(&tree()));
    r.helper.push_invoke(done(None));
    let said = r.exec.undo_change(hist[0].change_id).await.unwrap();
    assert_eq!(said, "Put back: New note");
    let read = r.helper.pap_reads().last().cloned().unwrap();
    assert_eq!(read.scope, PapScope::App(NOTES.into()));
    let inv = r.helper.invokes();
    let undo = inv.last().unwrap();
    assert_eq!(undo.action, "notes.undo");
    assert_eq!(undo.node, Some(4));
    assert_eq!(undo.params, json!({"token": "notes-k3x-1"}));
    assert_eq!(undo.pap_seq, SEQ);
    assert_eq!(undo.risk, Risk::Change);
}

#[tokio::test]
async fn failed_token_restores_task_snapshot() {
    let r = rig();
    let marks = r.file("Marks.xlsx", "v1");
    r.helper.set_documents(2, vec![marks]);
    let mut s = session();
    r.helper.push_invoke(done(Some(b"sheet-1")));
    step(
        &r,
        &mut s,
        VERB,
        app_verb("#2", "sheet.insert_row", json!({"above": 3})),
    )
    .await;
    r.helper.push_invoke(done(Some(b"sheet-2")));
    step(
        &r,
        &mut s,
        VERB,
        app_verb("#2", "sheet.insert_row", json!({"above": 4})),
    )
    .await;
    r.file("Marks.xlsx", "v3");
    *r.app.fail.lock().unwrap() = Some(UndoError::Failed(
        "The app couldn't take it back: it was closed.".into(),
    ));
    let hist = r.screen_history();
    let said = r.exec.undo_change(hist[1].change_id).await.unwrap();
    assert!(
        said.starts_with("Put back: Insert row in Marks.xlsx."),
        "{said}"
    );
    assert!(said.contains("before the task began"), "{said}");
    assert_eq!(r.read("Marks.xlsx").as_deref(), Some("v1"));
    // What it replaced is kept in the safe folder, not deleted.
    let kept = walk(&r.staging)
        .into_iter()
        .any(|p| fs::read_to_string(&p).ok().as_deref() == Some("v3"));
    assert!(kept, "the replaced version is in the safe folder");
    // The first step can't use the copy again: its undo says so, plainly.
    let err = r.exec.undo_change(hist[0].change_id).await.unwrap_err();
    let words = err.to_string();
    assert!(words.starts_with("I couldn't put that back:"), "{words}");
    assert!(words.contains("already put back"), "{words}");
    assert!(!words.contains("Put back:"), "{words}");
}

#[tokio::test]
async fn undo_failure_never_claims_success() {
    let r = rig();
    let marks = r.file("Marks.xlsx", "v1");
    r.helper.set_documents(2, vec![marks]);
    let mut s = session();
    r.helper.push_invoke(done(Some(b"sheet-1")));
    step(
        &r,
        &mut s,
        VERB,
        app_verb("#2", "sheet.insert_row", json!({"above": 3})),
    )
    .await;
    // The app can't, and the copy is gone from the safe folder.
    *r.app.fail.lock().unwrap() = Some(UndoError::Failed("The app couldn't take it back.".into()));
    fs::remove_dir_all(&r.staging).unwrap();
    r.file("Marks.xlsx", "v2");
    let id = r.screen_history()[0].change_id;
    let words = r.exec.undo_change(id).await.unwrap_err().to_string();
    assert!(words.contains("The app couldn't take it back"), "{words}");
    assert!(
        words.contains("I also couldn't put the files back"),
        "{words}"
    );
    assert_eq!(r.read("Marks.xlsx").as_deref(), Some("v2"));
    // Still listed as one that can be tried again.
    assert!(
        r.exec
            .history_with_state()
            .iter()
            .any(|(h, can)| h.change_id == id && *can)
    );
}

#[tokio::test]
async fn undo_none_raises_tier_to_asks_first() {
    let r = rig();
    let f = r.file("Essay.odt", "text");
    r.helper.set_file_token("tokE", &f);
    let mut s = session();
    let st = step(
        &r,
        &mut s,
        VERB,
        app_verb("#3", "files.open", json!({"file": "tokE"})),
    )
    .await;
    let SessionState::WaitingApproval { preview, .. } = st else {
        panic!("a change with no undo asks first: {st:?}");
    };
    assert!(preview.ends_with(CANT_UNDO), "{preview}");
    assert!(r.helper.invokes().is_empty(), "nothing before the yes");
    // The rule itself, outside a session.
    let action =
        parse_action(VERB, &app_verb("#3", "files.open", json!({"file": "tokE"}))).unwrap();
    let m = tree();
    let refs = pap_tree::Refs::new(&m);
    assert!(matches!(
        judge_pap(&action, &m, &refs, &NeverShow::default()),
        Verdict::AskFirst { .. }
    ));
    // `notes.new` (change, app undo) just happens.
    let action = parse_action(VERB, &app_verb("#4", "notes.new", json!({}))).unwrap();
    assert_eq!(
        judge_pap(&action, &m, &refs, &NeverShow::default()),
        Verdict::Allow
    );
}

#[tokio::test]
async fn plain_press_without_descriptor_is_not_raised() {
    let r = rig();
    let mut s = session();
    for node in ["#7", "#8"] {
        let st = step(&r, &mut s, ACT, json!({"node": node, "action": "press"})).await;
        assert_eq!(
            st,
            SessionState::Running,
            "no question for a plain press on {node}"
        );
    }
    assert_eq!(r.helper.invokes().len(), 2);
    assert!(
        r.screen_history().is_empty(),
        "a plain press is read, not a change"
    );
}

#[tokio::test]
async fn history_uses_app_label() {
    let r = rig();
    let marks = r.file("Physics/Marks.xlsx", "v1");
    r.helper.set_documents(2, vec![marks]);
    let mut events = r.exec.events().subscribe();
    let mut s = session();
    r.helper.push_invoke(done(Some(b"sheet-1")));
    step(
        &r,
        &mut s,
        VERB,
        app_verb("#2", "sheet.insert_row", json!({"above": 3})),
    )
    .await;
    let hist = r.screen_history();
    assert_eq!(hist[0].summary, "Insert row in Marks.xlsx");
    assert_eq!(hist[0].what, Some(ChangeWhat::Screen));
    let Some(SnapshotKind::AppToken {
        label, namespace, ..
    }) = hist[0].snapshot.as_ref().map(|s| &s.kind)
    else {
        panic!("the app's token is the undo");
    };
    assert_eq!(
        (label.as_str(), namespace.as_str()),
        ("Insert row in Marks.xlsx", "sheet")
    );
    // Events never name the file.
    let mut changed = Vec::new();
    while let Ok(e) = events.try_recv() {
        if let Response::Changed { summary, .. } = e {
            changed.push(summary);
        }
    }
    assert_eq!(changed, vec!["Insert row".to_string()]);
}

// ---- the carries from earlier reviews ----------------------------------------------------------

#[tokio::test]
async fn export_pdf_made_or_written_over_is_put_back() {
    let r = rig();
    let marks = r.file("Marks.xlsx", "sheet");
    r.file("Marks.pdf", "old pdf");
    r.file("Marksheet.txt", "not named after it");
    r.helper.set_documents(2, vec![marks]);
    let mut s = session();
    r.helper.push_invoke(done(None));
    let st = step(
        &r,
        &mut s,
        VERB,
        app_verb("#2", "sheet.export_pdf", json!({})),
    )
    .await;
    assert_eq!(st, SessionState::Running);
    // The export writes a new PDF beside it, and (another exporter) over the old one.
    r.file("Marks (2).pdf", "new pdf");
    r.file("Marks.pdf", "overwritten");
    let id = r.screen_history()[0].change_id;
    r.exec.undo_change(id).await.unwrap();
    assert_eq!(r.read("Marks.pdf").as_deref(), Some("old pdf"));
    assert!(
        r.read("Marks (2).pdf").is_none(),
        "the made PDF went to the safe folder"
    );
    assert_eq!(r.read("Marks.xlsx").as_deref(), Some("sheet"));
    assert_eq!(
        r.read("Marksheet.txt").as_deref(),
        Some("not named after it")
    );
}

#[tokio::test]
async fn whole_folder_over_the_cap_asks_and_says_undo_is_limited() {
    // A 1 kB cap stands for the real one.
    let r = rig_with(Some((1024, 1000)));
    r.file("Home/big.bin", &"x".repeat(4096));
    let tok = r.file("Home/notes.txt", "n");
    let folder = r.home.join("Home").to_string_lossy().into_owned();
    // The Files window shows the folder: its document.
    r.helper.set_documents(3, vec![folder]);
    r.helper.set_file_token("tokN", &tok);
    let mut s = session();
    let st = step(
        &r,
        &mut s,
        VERB,
        app_verb(
            "#3",
            "files.rename",
            json!({"file": "tokN", "name": "n2.txt"}),
        ),
    )
    .await;
    let SessionState::WaitingApproval { preview, .. } = st else {
        panic!("over the cap: asks first, never silently: {st:?}");
    };
    assert!(preview.contains(LIMITED_UNDO), "{preview}");
    assert!(preview.contains("too big"), "{preview}");
    assert!(r.helper.invokes().is_empty());
    // A yes still does it.
    say_yes(&r, &mut s).await;
    assert_eq!(r.helper.invokes().len(), 1);
}

#[tokio::test]
async fn files_rename_in_a_folder_view_is_put_back() {
    let r = rig();
    let a = r.file("Physics/A.txt", "alpha");
    let folder = r.home.join("Physics").to_string_lossy().into_owned();
    r.helper.set_documents(3, vec![folder]);
    r.helper.set_file_token("tokA", &a);
    let mut s = session();
    let st = step(
        &r,
        &mut s,
        VERB,
        app_verb(
            "#3",
            "files.rename",
            json!({"file": "tokA", "name": "A2.txt"}),
        ),
    )
    .await;
    assert_eq!(st, SessionState::Running);
    fs::rename(&a, r.home.join("Physics/A2.txt")).unwrap();
    let hist = r.screen_history();
    assert_eq!(hist[0].summary, "Rename in Physics");
    r.exec.undo_change(hist[0].change_id).await.unwrap();
    assert_eq!(r.read("Physics/A.txt").as_deref(), Some("alpha"));
    assert!(r.read("Physics/A2.txt").is_none());
}

#[tokio::test]
async fn a_file_token_nobody_can_name_asks_first() {
    let r = rig();
    let mut s = session();
    // The helper can't say which file `tokX` is.
    let st = step(
        &r,
        &mut s,
        VERB,
        app_verb(
            "#3",
            "files.rename",
            json!({"file": "tokX", "name": "B.txt"}),
        ),
    )
    .await;
    let SessionState::WaitingApproval { preview, .. } = st else {
        panic!("an unknown file: asks first: {st:?}");
    };
    assert!(preview.contains(LIMITED_UNDO), "{preview}");
}

fn walk(p: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![p.to_path_buf()];
    while let Some(q) = todo.pop() {
        match fs::read_dir(&q) {
            Ok(rd) => todo.extend(rd.flatten().map(|e| e.path())),
            Err(_) => out.push(q),
        }
    }
    out
}
