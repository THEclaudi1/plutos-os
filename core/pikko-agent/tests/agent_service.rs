//! The review requests through `Service`: the feature flag, the review
//! reply, the ask before an undo that reaches further, events with counts
//! only, the daily sweep's nudge, and that it is all off without a journal.

use std::fs;
use std::sync::Arc;

use pikko_agent::ipc::{
    ChangeWhat, JobEventKind, LineState, Request, Response, ReviewStatus, ReviewView,
};
use pikko_agent::journal::{Content, Journal, RunCtx};
use pikko_agent::model::{ChatClient, ModelChooser, ModelError, Msg, Reply, SpendTracker};
use pikko_agent::secrets::MemoryStore;
use pikko_agent::service::Service;
use pikko_agent::undo::FallbackUndo;
use pikko_agent::{Executor, Policy};
use serde_json::Value;
use uuid::Uuid;

struct Down;
#[async_trait::async_trait]
impl ChatClient for Down {
    async fn chat(&self, _: &[Msg], _: &[Value]) -> Result<Reply, ModelError> {
        Err(ModelError::Unreachable)
    }
}

fn service(dir: &std::path::Path, journal: Option<Arc<Journal>>) -> Service {
    let svc = Service::new(
        Executor::new(
            Policy::defaults(),
            pikko_agent::Registry::new(),
            Box::new(FallbackUndo::new(dir.join("staging"))),
        ),
        ModelChooser::new(
            Arc::new(Down),
            "http://127.0.0.1:1/v1".into(),
            "m".into(),
            Arc::new(MemoryStore::default()),
            Arc::new(SpendTracker::new(0.0)),
        ),
        Arc::new(pikko_agent::lock::NeverLocked),
    );
    match journal {
        Some(j) => svc.with_journal(j),
        None => svc,
    }
}

fn view(r: Response) -> ReviewView {
    match r {
        Response::ReviewState(v) => v,
        other => panic!("expected a review, got {other:?}"),
    }
}

#[tokio::test]
async fn without_a_journal_agent_mode_is_not_announced_and_reviews_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let svc = service(dir.path(), None);
    assert!(
        !svc.status()
            .await
            .features
            .iter()
            .any(|f| f == "agent_mode")
    );
    for req in [
        Request::ReviewOpen {
            run: Uuid::new_v4(),
        },
        Request::ReviewAccept {
            run: Uuid::new_v4(),
        },
        Request::ReviewUndo {
            run: Uuid::new_v4(),
            line: None,
            confirm: false,
            choice: None,
        },
    ] {
        assert!(matches!(svc.handle(req).await, Response::Error { .. }));
    }
}

#[tokio::test]
async fn the_review_flow_with_events_that_name_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    fs::create_dir_all(home.join("Downloads")).unwrap();
    let journal = Arc::new(
        Journal::open(dir.path().join("journal"))
            .unwrap()
            .with_home(home.clone()),
    );
    let svc = service(dir.path(), Some(journal.clone()));
    assert!(
        svc.status()
            .await
            .features
            .iter()
            .any(|f| f == "agent_mode")
    );
    let mut rx = svc.events.subscribe();

    let (job, run) = (Uuid::new_v4(), Uuid::new_v4());
    let ctx = RunCtx {
        run,
        job: Some(job),
        label: "Tidy my Downloads".into(),
    };
    let d = home.canonicalize().unwrap().join("Downloads");
    let folder = journal.create(&ctx, &d, "PDFs", Content::Folder).unwrap();
    fs::write(d.join("secret-name.pdf"), b"x").unwrap();
    let moved = journal
        .relocate(&ctx, &d.join("secret-name.pdf"), &folder.path, None)
        .unwrap();

    // Events say how many, never what.
    let mut texts = vec![];
    while let Ok(r) = rx.try_recv() {
        if let Response::JobEvent {
            id,
            run: r,
            kind,
            text,
            lines,
            ..
        } = r
        {
            assert_eq!((id, r, kind), (job, run, JobEventKind::Review));
            assert!(lines.is_empty());
            assert!(!text.contains("secret-name") && !text.contains("PDFs"));
            texts.push(text);
        }
    }
    assert_eq!(texts, ["1 change", "2 changes"]);

    let v = view(svc.handle(Request::ReviewOpen { run }).await);
    assert_eq!(v.state, ReviewStatus::Open);
    assert_eq!(v.job, Some(job));
    assert_eq!(v.lines.len(), 2);
    assert_eq!(v.lines[0].what, ChangeWhat::Created);
    assert_eq!(v.lines[1].label, "secret-name.pdf");

    // Undoing the folder reaches the move: it asks first and changes nothing.
    let asked = view(
        svc.handle(Request::ReviewUndo {
            run,
            line: Some(folder.entry),
            confirm: false,
            choice: None,
        })
        .await,
    );
    assert_eq!(asked.ask.map(|a| (a.line, a.also)), Some((folder.entry, 1)));
    assert!(folder.path.join("secret-name.pdf").exists());
    // Confirmed: both are put back.
    let done = view(
        svc.handle(Request::ReviewUndo {
            run,
            line: Some(folder.entry),
            confirm: true,
            choice: None,
        })
        .await,
    );
    assert!(done.ask.is_none());
    assert!(done.lines.iter().all(|l| l.state == LineState::Undone));
    assert!(d.join("secret-name.pdf").exists() && !folder.path.exists());
    let _ = moved;

    // Accept closes the card; asking again is harmless.
    let a = view(svc.handle(Request::ReviewAccept { run }).await);
    assert_eq!(a.state, ReviewStatus::Accepted);
    assert!(a.keep_until_unix.is_some());
    let a2 = view(svc.handle(Request::ReviewAccept { run }).await);
    assert_eq!(a2.keep_until_unix, a.keep_until_unix);
}

#[tokio::test]
async fn an_unknown_run_is_a_plain_error() {
    let dir = tempfile::tempdir().unwrap();
    let journal = Arc::new(Journal::open(dir.path().join("journal")).unwrap());
    let svc = service(dir.path(), Some(journal));
    let r = svc
        .handle(Request::ReviewOpen {
            run: Uuid::new_v4(),
        })
        .await;
    assert!(matches!(r, Response::Error { message } if message.contains("any more")));
}

#[tokio::test]
async fn the_daily_sweep_nudges_once_in_the_thread() {
    use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
    let dir = tempfile::tempdir().unwrap();
    let now = Arc::new(AtomicI64::new(1_800_000_000));
    let c = now.clone();
    let home = dir.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let journal = Arc::new(
        Journal::open(dir.path().join("journal"))
            .unwrap()
            .with_clock(Arc::new(move || c.load(SeqCst))),
    );
    let svc = service(dir.path(), Some(journal.clone()));
    let (job, run) = (Uuid::new_v4(), Uuid::new_v4());
    let ctx = RunCtx {
        run,
        job: Some(job),
        label: "the lab report".into(),
    };
    journal
        .create(
            &ctx,
            &home.canonicalize().unwrap(),
            "n.txt",
            Content::Text(b"x"),
        )
        .unwrap();
    now.fetch_add(14 * 86_400, SeqCst);
    let mut rx = svc.events.subscribe();
    svc.sweep_journal();
    svc.sweep_journal();
    let mut nudges = vec![];
    while let Ok(r) = rx.try_recv() {
        if let Response::JobEvent {
            id,
            kind: JobEventKind::Result,
            text,
            ..
        } = r
        {
            assert_eq!(id, job);
            nudges.push(text);
        }
    }
    assert_eq!(
        nudges,
        ["You still haven't looked at 1 change from the lab report."]
    );
}
