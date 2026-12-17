//! Agent mode, PR 4: a job with a grant runs a bounded tool loop and its
//! changes land in one review; without a grant, or with agent mode off, a run
//! is exactly what it was. Also "Stop all jobs".

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use pikko_agent::ipc::{
    JobEventKind, JobSchedule, JobSpec, JobView, Request, Response, RunGrant, Scope,
};
use pikko_agent::journal::Journal;
use pikko_agent::model::{ChatClient, ModelChooser, ModelError, Msg, Reply, SpendTracker};
use pikko_agent::secrets::MemoryStore;
use pikko_agent::service::Service;
use pikko_agent::standing::JobManager;
use pikko_agent::tool::{Registry, ToolCall};
use pikko_agent::tools::files_write::{self, Grant};
use pikko_agent::undo::FallbackUndo;
use pikko_agent::{Executor, Policy};
use serde_json::{Value, json};
use tokio::sync::Notify;
use uuid::Uuid;

/// Replies in order; the last one repeats. Counts the calls and can hold a
/// reply until told to go.
struct Scripted {
    replies: Mutex<Vec<Reply>>,
    calls: Arc<AtomicUsize>,
    gate: Option<(usize, Arc<Notify>, Arc<Notify>)>,
    seen: Mutex<Vec<Vec<String>>>,
    /// `{HOME}` in a reply's arguments becomes this.
    home: Mutex<String>,
}

#[async_trait]
impl ChatClient for Scripted {
    async fn chat(&self, msgs: &[Msg], _: &[Value]) -> Result<Reply, ModelError> {
        let n = self.calls.fetch_add(1, SeqCst) + 1;
        self.seen
            .lock()
            .unwrap()
            .push(msgs.iter().map(|m| m.content.clone()).collect());
        if let Some((at, entered, go)) = self.gate.as_ref().filter(|g| g.0 == n) {
            let _ = at;
            entered.notify_one();
            go.notified().await;
        }
        let mut q = self.replies.lock().unwrap();
        let reply = if q.len() > 1 {
            q.remove(0)
        } else {
            q[0].clone()
        };
        let home = self.home.lock().unwrap().clone();
        Ok(match reply {
            Reply::ToolCalls(calls) => Reply::ToolCalls(
                calls
                    .into_iter()
                    .map(|c| ToolCall {
                        tool: c.tool,
                        args: serde_json::from_str(&c.args.to_string().replace("{HOME}", &home))
                            .unwrap(),
                    })
                    .collect(),
            ),
            t => t,
        })
    }
}

struct Rig {
    _dir: tempfile::TempDir,
    home: PathBuf,
    svc: Arc<Service>,
    journal: Arc<Journal>,
    calls: Arc<AtomicUsize>,
    model: Arc<Scripted>,
}

fn rig_with(
    replies: Vec<Reply>,
    agent_mode: bool,
    gate: Option<(usize, Arc<Notify>, Arc<Notify>)>,
) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let home = base.join("home");
    for d in ["Downloads", "Documents"] {
        fs::create_dir_all(home.join(d)).unwrap();
    }
    let journal = Arc::new(
        Journal::open(base.join("journal"))
            .unwrap()
            .with_home(home.clone()),
    );
    let mut reg = Registry::new();
    let mut undo = FallbackUndo::new(base.join("staging"));
    if agent_mode {
        files_write::register(
            &mut reg,
            journal.clone(),
            Grant::for_home(&home, journal.dir()),
        );
        undo = undo.with_journal(journal.clone());
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let model = Arc::new(Scripted {
        replies: Mutex::new(replies),
        calls: calls.clone(),
        gate,
        seen: Mutex::new(vec![]),
        home: Mutex::new(home.to_string_lossy().into_owned()),
    });
    let mut svc = Service::new(
        Executor::new(Policy::defaults(), reg, Box::new(undo)),
        ModelChooser::new(
            model.clone(),
            "http://127.0.0.1:1/v1".into(),
            "m".into(),
            Arc::new(MemoryStore::default()),
            Arc::new(SpendTracker::new(0.0)),
        ),
        Arc::new(pikko_agent::lock::NeverLocked),
    )
    .with_jobs(JobManager::in_memory());
    if agent_mode {
        svc = svc.with_journal(journal.clone());
    }
    Rig {
        _dir: dir,
        home,
        svc: Arc::new(svc),
        journal,
        calls,
        model,
    }
}

fn rig(replies: Vec<Reply>) -> Rig {
    rig_with(replies, true, None)
}

fn create(name: &str) -> ToolCall {
    ToolCall {
        tool: "files.create".into(),
        args: json!({"folder": "{HOME}/Downloads", "name": name, "text": "x"}),
    }
}

fn text(t: &str) -> Reply {
    Reply::Text(t.into())
}

async fn run(rig: &Rig, s: JobSpec) -> (Uuid, Vec<Response>) {
    let (id, d) = due(rig, s);
    let mut rx = rig.svc.events.subscribe();
    rig.svc.run_job(d).await;
    (id, drain(&mut rx))
}

fn spec(grant: Option<RunGrant>) -> JobSpec {
    JobSpec {
        name: "Tidy".into(),
        what: "Make some files.".into(),
        schedule: JobSchedule::Manual,
        looks_at: vec![Scope::Files],
        does: String::new(),
        asks_first: vec![],
        never: vec![],
        grant: grant.map(Box::new),
    }
}

fn downloads_grant() -> RunGrant {
    RunGrant {
        folders: vec!["~/Downloads".into()],
        apps: vec!["files".into()],
        expires_unix: None,
    }
}

fn jobs(r: Response) -> Vec<JobView> {
    match r {
        Response::Jobs(j) => j,
        other => panic!("{other:?}"),
    }
}

/// Makes the job and returns its due run (the built-in brief goes first).
fn due(rig: &Rig, s: JobSpec) -> (Uuid, pikko_agent::standing::DueRun) {
    let first = rig.svc.jobs.take_due();
    for d in &first {
        rig.svc.jobs.finish(d.id, "ok", false);
    }
    let made = jobs(rig.svc.jobs.create(s));
    let id = made.iter().find(|j| j.builtin.is_none()).unwrap().id;
    rig.svc.jobs.run_now(id);
    let d = rig
        .svc
        .jobs
        .take_due()
        .into_iter()
        .find(|d| d.id == id)
        .unwrap();
    (id, d)
}

fn drain(rx: &mut tokio::sync::broadcast::Receiver<Response>) -> Vec<Response> {
    let mut v = Vec::new();
    loop {
        match rx.try_recv() {
            Ok(r) => v.push(r),
            // A long run outpaces the channel; the newest events are kept.
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => continue,
            Err(_) => break,
        }
    }
    v
}

fn kinds(v: &[Response]) -> Vec<JobEventKind> {
    v.iter()
        .filter_map(|r| match r {
            Response::JobEvent { kind, .. } => Some(*kind),
            _ => None,
        })
        .collect()
}

fn texts(v: &[Response], k: JobEventKind) -> Vec<String> {
    v.iter()
        .filter_map(|r| match r {
            Response::JobEvent { kind, text, .. } if *kind == k => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn downloads(rig: &Rig) -> usize {
    fs::read_dir(rig.home.join("Downloads")).unwrap().count()
}

// ------------------------------------------------------------ the loop

#[tokio::test]
async fn a_job_with_a_grant_loops_over_its_tools_and_ends_in_one_review() {
    let r = rig(vec![
        Reply::ToolCalls(vec![create("a.txt"), create("b.txt")]),
        Reply::ToolCalls(vec![create("c.txt")]),
        text("Made three files."),
    ]);
    let (_, ev) = run(&r, spec(Some(downloads_grant()))).await;
    // No question: the review is the approval.
    assert!(
        !kinds(&ev).contains(&JobEventKind::Question),
        "{:?}",
        kinds(&ev)
    );
    assert_eq!(downloads(&r), 3);
    assert_eq!(
        r.calls.load(SeqCst),
        3,
        "one model call per step of the loop"
    );
    assert!(texts(&ev, JobEventKind::Result)[0].ends_with("Made three files."));
    // One run, one review of three lines, never naming a file in the event.
    let runs = r.journal.run_ids();
    assert_eq!(runs.len(), 1);
    assert_eq!(r.journal.entries(runs[0]).len(), 3);
    let reviews = texts(&ev, JobEventKind::Review);
    assert!(reviews.last().unwrap().contains("3 changes"), "{reviews:?}");
    assert!(!reviews.iter().any(|t| t.contains(".txt")));
    // Undo all still works from the review.
    let back = r
        .svc
        .handle(Request::ReviewUndo {
            run: runs[0],
            line: None,
            confirm: false,
            choice: None,
        })
        .await;
    assert!(matches!(back, Response::ReviewState(_)), "{back:?}");
    assert_eq!(downloads(&r), 0);
}

#[tokio::test]
async fn the_model_sees_what_each_step_did() {
    let r = rig(vec![Reply::ToolCalls(vec![create("a.txt")]), text("ok")]);
    run(&r, spec(Some(downloads_grant()))).await;
    let seen = r.model.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert!(
        seen[1]
            .iter()
            .any(|m| m.contains("a.txt") || m.contains("Made 1 file")),
        "{:?}",
        seen[1]
    );
}

#[tokio::test]
async fn outside_the_grant_the_run_stops_at_a_question() {
    let r = rig(vec![
        Reply::ToolCalls(vec![ToolCall {
            tool: "files.create".into(),
            args: json!({"folder": "{HOME}/Documents", "name": "x.txt", "text": "x"}),
        }]),
        text("never reached"),
    ]);
    let (_, ev) = run(&r, spec(Some(downloads_grant()))).await;
    assert!(
        kinds(&ev).contains(&JobEventKind::Question),
        "{:?}",
        kinds(&ev)
    );
    assert_eq!(fs::read_dir(r.home.join("Documents")).unwrap().count(), 0);
}

#[tokio::test]
async fn without_a_grant_a_run_is_what_it_was_one_reply_and_a_question() {
    let r = rig(vec![
        Reply::ToolCalls(vec![create("a.txt")]),
        text("never reached"),
    ]);
    let (_, ev) = run(&r, spec(None)).await;
    assert!(kinds(&ev).contains(&JobEventKind::Question));
    assert_eq!(downloads(&r), 0);
    assert_eq!(r.calls.load(SeqCst), 1, "no loop without a grant");
}

#[tokio::test]
async fn with_agent_mode_off_a_grant_in_the_spec_changes_nothing() {
    // Same script, same job, once with a grant and once without: the events
    // and the number of model calls are identical, and nothing runs by itself.
    let script = || {
        vec![
            Reply::ToolCalls(vec![create("a.txt")]),
            text("never reached"),
        ]
    };
    let a = rig_with(script(), false, None);
    let (_, with) = run(&a, spec(Some(downloads_grant()))).await;
    let b = rig_with(script(), false, None);
    let (_, without) = run(&b, spec(None)).await;
    assert_eq!(kinds(&with), kinds(&without));
    assert_eq!(
        texts(&with, JobEventKind::Failed),
        texts(&without, JobEventKind::Failed)
    );
    assert_eq!(a.calls.load(SeqCst), 1);
    assert_eq!(b.calls.load(SeqCst), 1);
    assert_eq!(downloads(&a), 0);
}

#[tokio::test]
async fn a_run_stops_after_sixty_tool_calls_and_says_which_limit() {
    let five: Vec<ToolCall> = (0..5).map(|i| create(&format!("f{i}.txt"))).collect();
    // The names repeat: a taken name gets a number, so every call changes something.
    let r = rig(vec![Reply::ToolCalls(five)]);
    let (_, ev) = run(&r, spec(Some(downloads_grant()))).await;
    assert_eq!(downloads(&r), 60);
    assert_eq!(r.calls.load(SeqCst), 12);
    let result = texts(&ev, JobEventKind::Result).join("\n");
    assert!(result.contains("60 steps"), "{result}");
    assert_eq!(r.journal.entries(r.journal.run_ids()[0]).len(), 60);
}

#[tokio::test]
async fn a_run_stops_after_forty_model_calls_and_says_which_limit() {
    let r = rig(vec![Reply::ToolCalls(vec![create("f.txt")])]);
    let (_, ev) = run(&r, spec(Some(downloads_grant()))).await;
    assert_eq!(r.calls.load(SeqCst), 40);
    assert_eq!(downloads(&r), 40);
    let result = texts(&ev, JobEventKind::Result).join("\n");
    assert!(result.contains("40 times"), "{result} {:?}", kinds(&ev));
}

// ------------------------------------------------------------ stop all jobs

#[tokio::test]
async fn stop_all_stops_a_running_loop_pauses_every_job_and_keeps_the_review() {
    let entered = Arc::new(Notify::new());
    let go = Arc::new(Notify::new());
    // The second model call is held until StopAll has been answered.
    let r = rig_with(
        vec![
            Reply::ToolCalls(vec![create("a.txt")]),
            Reply::ToolCalls(vec![create("b.txt")]),
            text("done"),
        ],
        true,
        Some((2, entered.clone(), go.clone())),
    );
    let (id, d) = due(&r, spec(Some(downloads_grant())));
    let mut rx = r.svc.events.subscribe();
    let svc = r.svc.clone();
    let task = tokio::spawn(async move { svc.run_job(d).await });
    entered.notified().await;
    let reply = r.svc.handle(Request::StopAll).await;
    match reply {
        Response::AllStopped {
            jobs,
            runs,
            approvals,
        } => {
            assert_eq!((jobs, runs, approvals), (2, 1, 0), "the brief and the job");
        }
        other => panic!("{other:?}"),
    }
    // Right away, before the stopped run has even finished its model call, the
    // list already says paused, so a menu bar counting running jobs drops them.
    let now = jobs(r.svc.jobs.list_response());
    assert!(
        now.iter()
            .all(|j| j.state == pikko_agent::ipc::JobState::Paused),
        "{now:?}"
    );
    go.notify_one();
    task.await.unwrap();
    let ev = drain(&mut rx);
    // The loop stopped at the next call: the second file was never made.
    assert_eq!(downloads(&r), 1);
    let result = texts(&ev, JobEventKind::Result).join("\n");
    assert!(result.contains("stopped"), "{result}");
    // What was done is in a review the person can still use.
    let runs = r.journal.run_ids();
    assert_eq!(r.journal.entries(runs[0]).len(), 1);
    // Every job is paused and none is running.
    let list = jobs(r.svc.jobs.list_response());
    assert!(
        list.iter()
            .all(|j| j.state == pikko_agent::ipc::JobState::Paused),
        "{list:?}"
    );
    assert!(list.iter().any(|j| j.id == id));
    // It undid nothing.
    assert_eq!(downloads(&r), 1);
}

#[tokio::test]
async fn stop_all_declines_what_jobs_wait_on_and_leaves_the_persons_own_questions() {
    let r = rig(vec![Reply::ToolCalls(vec![create("a.txt")])]);
    let (_, ev) = run(&r, spec(None)).await;
    assert!(kinds(&ev).contains(&JobEventKind::Question));
    // The person's own ask, not a job's.
    let own = r
        .svc
        .handle(Request::Ask {
            text: "make a file".into(),
            stream: false,
            accept: vec![],
        })
        .await;
    let _ = own;
    let before = r.svc.executor.pending_count();
    assert!(before >= 1);
    match r.svc.handle(Request::StopAll).await {
        Response::AllStopped { approvals, .. } => assert_eq!(approvals, 1),
        other => panic!("{other:?}"),
    }
    assert_eq!(r.svc.executor.pending_count(), before - 1);
}

#[tokio::test]
async fn stop_all_with_nothing_running_still_pauses_and_counts() {
    let r = rig(vec![text("x")]);
    match r.svc.handle(Request::StopAll).await {
        Response::AllStopped {
            jobs,
            runs,
            approvals,
        } => assert_eq!((jobs, runs, approvals), (1, 0, 0)),
        other => panic!("{other:?}"),
    }
}
