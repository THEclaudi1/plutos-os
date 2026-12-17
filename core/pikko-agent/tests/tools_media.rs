use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use pikko_agent::tool::{Outcome, Registry, ToolCall, ToolError};
use pikko_agent::tools::media::{self, MediaCmd, MediaControl, NO_PLAYER, pick_player};
use pikko_agent::undo::FallbackUndo;
use pikko_agent::{Executor, Policy, Submit};
use serde_json::json;

#[derive(Default)]
struct FakeMedia {
    sent: Mutex<Vec<MediaCmd>>,
    no_player: bool,
}

#[async_trait]
impl MediaControl for FakeMedia {
    async fn send(&self, cmd: MediaCmd) -> Result<String, ToolError> {
        if self.no_player {
            return Err(ToolError::Failed(NO_PLAYER.into()));
        }
        self.sent.lock().unwrap().push(cmd);
        Ok(cmd.done_message().into())
    }
}

fn executor(control: Arc<FakeMedia>) -> Executor {
    let mut reg = Registry::new();
    media::register(&mut reg, control);
    let dir = tempfile::tempdir().unwrap();
    Executor::new(
        Policy::defaults(),
        reg,
        Box::new(FallbackUndo::new(dir.path().join("staging"))),
    )
}

fn call(tool: &str) -> ToolCall {
    ToolCall {
        tool: tool.into(),
        args: json!({}),
    }
}

#[test]
fn the_messages_are_plain_words() {
    assert_eq!(MediaCmd::Play.done_message(), "Playing.");
    assert_eq!(MediaCmd::Pause.done_message(), "Paused.");
    assert_eq!(MediaCmd::Next.done_message(), "Skipped to the next track.");
    assert_eq!(NO_PLAYER, "Nothing is playing music right now.");
}

#[tokio::test]
async fn media_tools_just_do_it_and_take_no_snapshot() {
    let control = Arc::new(FakeMedia::default());
    let ex = executor(control.clone());
    for (tool, cmd) in [
        ("media.play", MediaCmd::Play),
        ("media.pause", MediaCmd::Pause),
        ("media.next", MediaCmd::Next),
    ] {
        match ex.submit(call(tool), false).await {
            Submit::Done {
                outcome:
                    Outcome::Done {
                        message,
                        result: None,
                    },
                change_id,
            } => {
                assert_eq!(message, cmd.done_message());
                assert_eq!(change_id, None, "{tool} has nothing to put back");
            }
            other => panic!("{tool}: {other:?}"),
        }
        assert_eq!(control.sent.lock().unwrap().last(), Some(&cmd));
    }
    assert!(ex.history().iter().all(|h| h.snapshot.is_none()));
}

#[tokio::test]
async fn no_player_is_said_plainly_and_changes_nothing() {
    let ex = executor(Arc::new(FakeMedia {
        no_player: true,
        ..Default::default()
    }));
    match ex.submit(call("media.play"), false).await {
        Submit::Refused(message) => assert_eq!(message, NO_PLAYER),
        other => panic!("{other:?}"),
    }
    assert!(ex.history().is_empty());
}

#[test]
fn media_is_just_does_it_by_default() {
    let p = Policy::defaults();
    for action in ["media.play", "media.pause", "media.next"] {
        assert_eq!(
            p.tier_for(action),
            pikko_agent::Tier::JustDoesIt,
            "{action}"
        );
    }
}

#[test]
fn the_playing_player_is_chosen_else_the_first() {
    let p = |v: &[(&str, Option<&str>)]| -> Vec<(String, Option<String>)> {
        v.iter()
            .map(|(n, s)| (n.to_string(), s.map(str::to_string)))
            .collect()
    };
    assert_eq!(pick_player(&p(&[])), None);
    assert_eq!(
        pick_player(&p(&[
            ("org.mpris.MediaPlayer2.a", Some("Paused")),
            ("org.mpris.MediaPlayer2.b", Some("Playing"))
        ])),
        Some("org.mpris.MediaPlayer2.b")
    );
    assert_eq!(
        pick_player(&p(&[
            ("org.mpris.MediaPlayer2.a", Some("Stopped")),
            ("org.mpris.MediaPlayer2.b", None)
        ])),
        Some("org.mpris.MediaPlayer2.a")
    );
}

#[test]
fn media_tools_are_registered_on_linux_only() {
    let dir = tempfile::tempdir().unwrap();
    let reg = pikko_agent::tools::default_registry(
        Arc::new(pikko_agent::undo::FakeRunner::new("")),
        dir.path().join("staging"),
    );
    assert_eq!(reg.get("media.play").is_some(), cfg!(target_os = "linux"));
}
