//! Music controls: play, pause and next track, through MPRIS on Linux. Fixed
//! D-Bus calls only. These are the tools allowed on the lock screen.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::tool::{ActionPlan, Outcome, Registry, Tool, ToolError};

/// What to tell the person when no music player is running.
pub const NO_PLAYER: &str = "Nothing is playing music right now.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaCmd {
    Play,
    Pause,
    Next,
}

impl MediaCmd {
    pub fn tool_name(self) -> &'static str {
        match self {
            MediaCmd::Play => "media.play",
            MediaCmd::Pause => "media.pause",
            MediaCmd::Next => "media.next",
        }
    }

    /// What to say once it's done.
    pub fn done_message(self) -> &'static str {
        match self {
            MediaCmd::Play => "Playing.",
            MediaCmd::Pause => "Paused.",
            MediaCmd::Next => "Skipped to the next track.",
        }
    }

    /// The MPRIS method.
    pub fn method(self) -> &'static str {
        match self {
            MediaCmd::Play => "Play",
            MediaCmd::Pause => "Pause",
            MediaCmd::Next => "Next",
        }
    }

    fn summary(self) -> &'static str {
        match self {
            MediaCmd::Play => "Play music",
            MediaCmd::Pause => "Pause music",
            MediaCmd::Next => "Skip to the next track",
        }
    }

    fn description(self) -> &'static str {
        match self {
            MediaCmd::Play => "Play or resume music in the music player.",
            MediaCmd::Pause => "Pause the music that is playing.",
            MediaCmd::Next => "Skip to the next song or track.",
        }
    }
}

/// Something that controls the music player.
#[async_trait]
pub trait MediaControl: Send + Sync {
    /// Sends the command; returns what to tell the person.
    async fn send(&self, cmd: MediaCmd) -> Result<String, ToolError>;
}

/// Adds `media.play`, `media.pause` and `media.next`, controlled by `control`.
pub fn register(reg: &mut Registry, control: Arc<dyn MediaControl>) {
    for cmd in [MediaCmd::Play, MediaCmd::Pause, MediaCmd::Next] {
        reg.register(Box::new(MediaTool {
            cmd,
            control: control.clone(),
        }));
    }
}

struct MediaTool {
    cmd: MediaCmd,
    control: Arc<dyn MediaControl>,
}

#[async_trait]
impl Tool for MediaTool {
    fn name(&self) -> &'static str {
        self.cmd.tool_name()
    }
    fn action(&self) -> &'static str {
        self.cmd.tool_name()
    }
    fn description(&self) -> &'static str {
        self.cmd.description()
    }
    fn schema(&self) -> Value {
        json!({"type":"object","properties":{}})
    }
    async fn plan(&self, _args: &Value) -> Result<ActionPlan, ToolError> {
        Ok(ActionPlan {
            action: self.cmd.tool_name().into(),
            summary: self.cmd.summary().into(),
            details: vec![],
            needs_undo: false,
            approve_label: None,
        })
    }
    async fn apply(&self, _plan: &ActionPlan, _args: &Value) -> Result<Outcome, ToolError> {
        let message = self.control.send(self.cmd).await?;
        Ok(Outcome::Done {
            message,
            result: None,
        })
    }
}

/// The player to control, from (bus name, `PlaybackStatus`) pairs in order:
/// the one that is playing, else the first.
pub fn pick_player(players: &[(String, Option<String>)]) -> Option<&str> {
    players
        .iter()
        .find(|(_, status)| status.as_deref() == Some("Playing"))
        .or_else(|| players.first())
        .map(|(name, _)| name.as_str())
}

/// MPRIS players on the session bus.
#[cfg(target_os = "linux")]
pub struct MprisControl;

#[cfg(target_os = "linux")]
mod mpris {
    use std::time::Duration;

    use zbus::proxy::{Builder, CacheProperties};
    use zbus::{Connection, Proxy};

    use super::{MediaCmd, pick_player};

    const PREFIX: &str = "org.mpris.MediaPlayer2.";
    const PATH: &str = "/org/mpris/MediaPlayer2";
    const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
    /// The most one command may take, players included.
    pub const TIMEOUT: Duration = Duration::from_secs(5);

    async fn player(conn: &Connection, name: String) -> zbus::Result<Proxy<'static>> {
        Builder::new(conn)
            .destination(name)
            .path(PATH)
            .interface(PLAYER)
            .cache_properties(CacheProperties::No)
            .build()
            .await
    }

    /// Sends `cmd` to the chosen player. `Ok(false)` means there is none.
    pub async fn send(cmd: MediaCmd) -> zbus::Result<bool> {
        let conn = Connection::session().await?;
        let bus = zbus::fdo::DBusProxy::new(&conn).await?;
        let mut names: Vec<String> = bus
            .list_names()
            .await?
            .into_iter()
            .map(|n| n.to_string())
            .filter(|n| n.starts_with(PREFIX))
            .collect();
        names.sort();
        let mut players = Vec::with_capacity(names.len());
        for name in names {
            // A player that doesn't answer still counts; it just isn't playing.
            let status = match player(&conn, name.clone()).await {
                Ok(p) => p.get_property::<String>("PlaybackStatus").await.ok(),
                Err(_) => None,
            };
            players.push((name, status));
        }
        let Some(name) = pick_player(&players) else {
            return Ok(false);
        };
        player(&conn, name.to_string())
            .await?
            .call_method(cmd.method(), &())
            .await?;
        Ok(true)
    }
}

#[cfg(target_os = "linux")]
#[async_trait]
impl MediaControl for MprisControl {
    async fn send(&self, cmd: MediaCmd) -> Result<String, ToolError> {
        match tokio::time::timeout(mpris::TIMEOUT, mpris::send(cmd)).await {
            Ok(Ok(true)) => Ok(cmd.done_message().into()),
            Ok(Ok(false)) => Err(ToolError::Failed(NO_PLAYER.into())),
            Ok(Err(_)) | Err(_) => Err(ToolError::Failed(
                "I couldn't reach the music player.".into(),
            )),
        }
    }
}
