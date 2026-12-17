//! MPRIS for Pikko Music (`org.mpris.MediaPlayer2.pikko-music`). It drives
//! anything that implements [`Transport`], so the lock screen and SP1's
//! `MprisControl` control Music with no new code in agentd. Metadata is plain
//! text only.

use crate::library::Track;
use crate::names::MPRIS_SUFFIX;
use mpris_server::zbus::{self, fdo};
use mpris_server::{
    LoopStatus, Metadata, PlaybackRate, PlaybackStatus, PlayerInterface, Property, RootInterface,
    Server, Time, TrackId, Volume,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Playing,
    Paused,
    Stopped,
}

/// A snapshot of what is playing, for MPRIS to publish.
#[derive(Clone, Debug)]
pub struct NowPlaying {
    pub status: Status,
    pub track: Option<Track>,
    pub position_s: u32,
}

/// What MPRIS can ask of a player. Calls return at once.
pub trait Transport: Send + Sync + 'static {
    fn play(&self);
    fn pause(&self);
    fn play_pause(&self);
    fn next(&self);
    fn previous(&self);
    fn now_playing(&self) -> NowPlaying;
}

fn status_of(s: Status) -> PlaybackStatus {
    match s {
        Status::Playing => PlaybackStatus::Playing,
        Status::Paused => PlaybackStatus::Paused,
        Status::Stopped => PlaybackStatus::Stopped,
    }
}

/// Plain-text metadata: title, artist, album, length and a track id.
pub fn metadata_of(np: &NowPlaying) -> Metadata {
    let Some(t) = &np.track else {
        return Metadata::new();
    };
    let id = TrackId::try_from(format!("/org/pikkoos/music/track/{}", t.id.max(0)))
        .unwrap_or(TrackId::NO_TRACK);
    Metadata::builder()
        .trackid(id)
        .title(t.title.clone())
        .artist([t.artist.clone()])
        .album(t.album.clone())
        .length(Time::from_secs(i64::from(t.duration_s)))
        .build()
}

pub struct MprisPlayer {
    t: Arc<dyn Transport>,
}

impl RootInterface for MprisPlayer {
    async fn raise(&self) -> fdo::Result<()> {
        Ok(())
    }
    async fn quit(&self) -> fdo::Result<()> {
        Ok(())
    }
    async fn can_quit(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn set_fullscreen(&self, _: bool) -> zbus::Result<()> {
        Ok(())
    }
    async fn can_set_fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn can_raise(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn has_track_list(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn identity(&self) -> fdo::Result<String> {
        Ok("Plutos Music".into())
    }
    async fn desktop_entry(&self) -> fdo::Result<String> {
        Ok("pikko-music".into())
    }
    async fn supported_uri_schemes(&self) -> fdo::Result<Vec<String>> {
        Ok(vec!["file".into()])
    }
    async fn supported_mime_types(&self) -> fdo::Result<Vec<String>> {
        Ok(vec![
            "audio/mpeg".into(),
            "audio/flac".into(),
            "audio/ogg".into(),
            "audio/x-wav".into(),
        ])
    }
}

impl PlayerInterface for MprisPlayer {
    async fn next(&self) -> fdo::Result<()> {
        self.t.next();
        Ok(())
    }
    async fn previous(&self) -> fdo::Result<()> {
        self.t.previous();
        Ok(())
    }
    async fn pause(&self) -> fdo::Result<()> {
        self.t.pause();
        Ok(())
    }
    async fn play_pause(&self) -> fdo::Result<()> {
        self.t.play_pause();
        Ok(())
    }
    async fn stop(&self) -> fdo::Result<()> {
        // Stop is a pause here: the queue and position are kept.
        self.t.pause();
        Ok(())
    }
    async fn play(&self) -> fdo::Result<()> {
        self.t.play();
        Ok(())
    }
    async fn seek(&self, _: Time) -> fdo::Result<()> {
        Ok(())
    }
    async fn set_position(&self, _: TrackId, _: Time) -> fdo::Result<()> {
        Ok(())
    }
    async fn open_uri(&self, _: String) -> fdo::Result<()> {
        // Nothing is opened from a URI; the library is the only source.
        Ok(())
    }
    async fn playback_status(&self) -> fdo::Result<PlaybackStatus> {
        Ok(status_of(self.t.now_playing().status))
    }
    async fn loop_status(&self) -> fdo::Result<LoopStatus> {
        Ok(LoopStatus::None)
    }
    async fn set_loop_status(&self, _: LoopStatus) -> zbus::Result<()> {
        Ok(())
    }
    async fn rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }
    async fn set_rate(&self, _: PlaybackRate) -> zbus::Result<()> {
        Ok(())
    }
    async fn shuffle(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn set_shuffle(&self, _: bool) -> zbus::Result<()> {
        Ok(())
    }
    async fn metadata(&self) -> fdo::Result<Metadata> {
        Ok(metadata_of(&self.t.now_playing()))
    }
    async fn volume(&self) -> fdo::Result<Volume> {
        Ok(1.0)
    }
    async fn set_volume(&self, _: Volume) -> zbus::Result<()> {
        Ok(())
    }
    async fn position(&self) -> fdo::Result<Time> {
        Ok(Time::from_secs(i64::from(self.t.now_playing().position_s)))
    }
    async fn minimum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }
    async fn maximum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }
    async fn can_go_next(&self) -> fdo::Result<bool> {
        Ok(true)
    }
    async fn can_go_previous(&self) -> fdo::Result<bool> {
        Ok(true)
    }
    async fn can_play(&self) -> fdo::Result<bool> {
        Ok(true)
    }
    async fn can_pause(&self) -> fdo::Result<bool> {
        Ok(true)
    }
    async fn can_seek(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn can_control(&self) -> fdo::Result<bool> {
        Ok(true)
    }
}

/// The running MPRIS service. Keep it alive for as long as the player lives.
pub struct MprisHandle {
    ping: async_channel::Sender<()>,
    _server: Arc<Server<MprisPlayer>>,
}

impl MprisHandle {
    /// Tell the bus that the status or the track changed. Cheap and never
    /// blocks; bursts collapse into one `PropertiesChanged`.
    pub fn changed(&self) {
        let _ = self.ping.try_send(());
    }
}

/// Claims `org.mpris.MediaPlayer2.pikko-music` on the session bus.
pub async fn serve(t: Arc<dyn Transport>) -> zbus::Result<MprisHandle> {
    let server = Arc::new(Server::new(MPRIS_SUFFIX, MprisPlayer { t: t.clone() }).await?);
    let (ping, pings) = async_channel::bounded::<()>(1);
    let s = server.clone();
    // Signals go out from their own thread, never from the caller's.
    std::thread::Builder::new()
        .name("mpris-notify".into())
        .spawn(move || {
            futures_lite::future::block_on(async move {
                while pings.recv().await.is_ok() {
                    let np = t.now_playing();
                    let _ = s
                        .properties_changed([
                            Property::PlaybackStatus(status_of(np.status)),
                            Property::Metadata(metadata_of(&np)),
                        ])
                        .await;
                }
            })
        })
        .map_err(|e| zbus::Error::Failure(e.to_string()))?;
    Ok(MprisHandle {
        ping,
        _server: server,
    })
}
