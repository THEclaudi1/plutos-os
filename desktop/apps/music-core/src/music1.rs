//! `org.pikkoos.Music1`: the one door for "play my focus mix". The method takes
//! one of seven fixed names and nothing else; free text never gets past it.
//! The interface is committed as `data/org.pikkoos.Music1.xml`, which the agent
//! core tests against.

use crate::mixes::Mix;
use std::sync::Arc;
use zbus::fdo;

/// What the service calls once a name has been accepted.
pub trait MixSink: Send + Sync + 'static {
    fn play_mix(&self, m: Mix) -> Result<(), String>;
}

/// The seven accepted names, exactly as they cross the bus.
pub const MIX_NAMES: [(&str, Mix); 7] = [
    ("recently_added", Mix::RecentlyAdded),
    ("on_repeat", Mix::OnRepeat),
    ("focus", Mix::Focus),
    ("evening", Mix::Evening),
    ("workout", Mix::Workout),
    ("tamil", Mix::Tamil),
    ("hindi", Mix::Hindi),
];

/// Exact, case-sensitive match against the seven names.
pub fn mix_from_name(name: &str) -> Option<Mix> {
    MIX_NAMES.iter().find(|(n, _)| *n == name).map(|(_, m)| *m)
}

pub struct Music1Service {
    sink: Arc<dyn MixSink>,
}

impl Music1Service {
    pub fn new(sink: Arc<dyn MixSink>) -> Self {
        Music1Service { sink }
    }
}

#[zbus::interface(name = "org.pikkoos.Music1")]
impl Music1Service {
    // Starts one of the seven mixes. Anything else is an InvalidArgs error.
    // (A plain comment: a doc comment would end up in the introspection XML.)
    pub async fn play_mix(&self, mix: &str) -> fdo::Result<()> {
        let m = mix_from_name(mix)
            .ok_or_else(|| fdo::Error::InvalidArgs("That is not one of the seven mixes.".into()))?;
        self.sink.play_mix(m).map_err(fdo::Error::Failed)
    }
}

/// Serves `Music1Service` on the session bus under the fixed name and path.
pub async fn serve(sink: Arc<dyn MixSink>) -> zbus::Result<zbus::Connection> {
    zbus::connection::Builder::session()
        .name(crate::names::MUSIC1_NAME)
        .serve_at(crate::names::MUSIC1_PATH, Music1Service::new(sink))
        .build()
        .await
}
