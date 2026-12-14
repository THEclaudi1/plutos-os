//! An approval's outcome is published, so the app that asked learns what happened.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use pikko_agent::ipc::{Response, Settled};
use pikko_agent::tool::*;
use pikko_agent::undo::FallbackUndo;
use pikko_agent::{Executor, Policy};
use serde_json::{Value, json};
use tokio::sync::broadcast::Receiver;
use uuid::Uuid;

/// Asks first, needs no restore point; does what its arguments say.
struct Probe;

#[async_trait]
impl Tool for Probe {
    fn name(&self) -> &'static str {
        "apps.install"
    }
    fn action(&self) -> &'static str {
        "apps.install"
    }
    fn schema(&self) -> Value {
        json!({"type": "object"})
    }
    fn irreversible(&self) -> bool {
        true
    }
    async fn plan(&self, _: &Value) -> Result<ActionPlan, ToolError> {
        Ok(ActionPlan {
            action: "apps.install".into(),
            summary: "Install a thing".into(),
            details: vec![],
            needs_undo: false,
            approve_label: None,
        })
    }
    async fn apply(&self, _: &ActionPlan, args: &Value) -> Result<Outcome, ToolError> {
        if args["fail"] == true {
            return Err(ToolError::Failed("The store didn't answer.".into()));
        }
        let result = match args["big"].as_u64() {
            Some(n) => json!({"blob": "x".repeat(n as usize)}),
            None => json!({"installed": "notes"}),
        };
        Ok(Outcome::Done {
            message: "Installed.".into(),
            result: Some(result),
        })
    }
}

fn executor(tmp: &std::path::Path) -> Executor {
    let mut reg = Registry::new();
    reg.register(Box::new(Probe));
    Executor::new(
        Policy::defaults(),
        reg,
        Box::new(FallbackUndo::new(tmp.join("staging"))),
    )
}

async fn ask(ex: &Executor, args: Value) -> Uuid {
    match ex
        .submit(
            ToolCall {
                tool: "apps.install".into(),
                args,
            },
            false,
        )
        .await
    {
        pikko_agent::executor::Submit::NeedsApproval { id, .. } => id,
        other => panic!("{other:?}"),
    }
}

fn settled(rx: &mut Receiver<Response>) -> Option<Response> {
    loop {
        match rx.try_recv() {
            Ok(r @ Response::ApprovalSettled { .. }) => return Some(r),
            Ok(_) => continue,
            Err(_) => return None,
        }
    }
}

#[tokio::test]
async fn approve_publishes_settled_with_the_result() {
    let tmp = tempfile::tempdir().unwrap();
    let ex = executor(tmp.path());
    let mut rx = ex.events().subscribe();
    let id = ask(&ex, json!({})).await;
    assert!(settled(&mut rx).is_none(), "nothing settled yet");
    ex.approve(id).await.unwrap();
    let Some(Response::ApprovalSettled {
        id: got,
        how,
        message,
        result,
        ..
    }) = settled(&mut rx)
    else {
        panic!("no event")
    };
    assert_eq!(got, id);
    assert_eq!(how, Settled::Approved);
    assert_eq!(message, "Installed.");
    assert_eq!(result.unwrap()["installed"], "notes");
}

#[tokio::test]
async fn decline_publishes_declined() {
    let tmp = tempfile::tempdir().unwrap();
    let ex = executor(tmp.path());
    let mut rx = ex.events().subscribe();
    let id = ask(&ex, json!({})).await;
    ex.decline(id).await;
    let Some(Response::ApprovalSettled {
        id: got,
        how,
        result,
        change_id,
        ..
    }) = settled(&mut rx)
    else {
        panic!("no event")
    };
    assert_eq!((got, how), (id, Settled::Declined));
    assert!(result.is_none() && change_id.is_none());
}

#[tokio::test]
async fn expiry_publishes_expired() {
    let tmp = tempfile::tempdir().unwrap();
    let start = Instant::now();
    let offset = Arc::new(Mutex::new(Duration::ZERO));
    let o = offset.clone();
    let ex = executor(tmp.path()).with_clock(Arc::new(move || start + *o.lock().unwrap()));
    let mut rx = ex.events().subscribe();
    let id = ask(&ex, json!({})).await;
    *offset.lock().unwrap() = Duration::from_secs(9 * 60);
    ex.sweep_expired();
    assert!(settled(&mut rx).is_none(), "still waiting at nine minutes");
    *offset.lock().unwrap() = Duration::from_secs(10 * 60 + 1);
    ex.sweep_expired();
    let Some(Response::ApprovalSettled { id: got, how, .. }) = settled(&mut rx) else {
        panic!("no event")
    };
    assert_eq!((got, how), (id, Settled::Expired));
    ex.sweep_expired();
    assert!(settled(&mut rx).is_none(), "said once");
    // Answering too late says so as well, once, for an approval nobody swept.
    let late = ask(&ex, json!({})).await;
    *offset.lock().unwrap() = Duration::from_secs(30 * 60);
    assert!(ex.approve(late).await.is_err());
    let Some(Response::ApprovalSettled { id: got, how, .. }) = settled(&mut rx) else {
        panic!("no event")
    };
    assert_eq!((got, how), (late, Settled::Expired));
}

#[tokio::test]
async fn tool_failure_publishes_failed_with_plain_words() {
    let tmp = tempfile::tempdir().unwrap();
    let ex = executor(tmp.path());
    let mut rx = ex.events().subscribe();
    let id = ask(&ex, json!({"fail": true})).await;
    assert!(ex.approve(id).await.is_err());
    let Some(Response::ApprovalSettled {
        id: got,
        how,
        message,
        result,
        ..
    }) = settled(&mut rx)
    else {
        panic!("no event")
    };
    assert_eq!((got, how), (id, Settled::Failed));
    assert_eq!(message, "The store didn't answer.");
    assert!(result.is_none());
}

#[tokio::test]
async fn unknown_id_publishes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let ex = executor(tmp.path());
    let mut rx = ex.events().subscribe();
    let nobody = Uuid::new_v4();
    assert!(ex.approve(nobody).await.is_err());
    ex.decline(nobody).await;
    assert!(settled(&mut rx).is_none());
    // A second answer to a settled one is unknown too.
    let id = ask(&ex, json!({})).await;
    ex.approve(id).await.unwrap();
    assert!(settled(&mut rx).is_some());
    assert!(ex.approve(id).await.is_err());
    ex.decline(id).await;
    assert!(settled(&mut rx).is_none());
}

#[tokio::test]
async fn oversized_result_is_dropped_not_truncated_mid_json() {
    let tmp = tempfile::tempdir().unwrap();
    let ex = executor(tmp.path());
    let mut rx = ex.events().subscribe();
    let id = ask(&ex, json!({"big": 5000})).await;
    ex.approve(id).await.unwrap();
    let r = settled(&mut rx).expect("no event");
    let Response::ApprovalSettled { how, result, .. } = &r else {
        panic!("no event")
    };
    assert_eq!(*how, Settled::Approved);
    assert!(result.is_none(), "dropped whole");
    // The line on the wire is still valid JSON.
    serde_json::from_str::<Value>(&serde_json::to_string(&r).unwrap()).unwrap();
    // Right at the limit still fits.
    let id = ask(&ex, json!({"big": 3000})).await;
    ex.approve(id).await.unwrap();
    let Some(Response::ApprovalSettled { result, .. }) = settled(&mut rx) else {
        panic!("no event")
    };
    assert!(result.is_some());
}
