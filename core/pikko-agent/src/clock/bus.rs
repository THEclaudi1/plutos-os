//! `pikko-ringer` on the session bus; its activation file starts it.

use std::collections::HashMap;
use std::time::Duration;

use async_trait::async_trait;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::time::timeout;
use zbus::zvariant::DynamicType;
use zbus::{Connection, Message};

use super::{Reading, Ring, Ringer, RingerError, Snoozed, State};

/// The name on the bus, and of the interface.
const NAME: &str = "org.pikkoos.Ringer1";
const PATH: &str = "/org/pikkoos/Ringer1";
/// For a question. The ringer may have to be started for it.
const ANSWER_WITHIN: Duration = Duration::from_secs(5);
/// For a change: it is on the disk before the answer comes.
const DONE_WITHIN: Duration = Duration::from_secs(8);

pub struct SessionRinger;

/// The names in what `State` says.
#[derive(Deserialize)]
struct Names {
    alarms: Vec<Name>,
    timers: Vec<Name>,
}

#[derive(Deserialize)]
struct Name {
    id: u32,
    name: String,
}

impl Names {
    fn by_number(self) -> HashMap<u32, String> {
        let all = self.alarms.into_iter().chain(self.timers);
        all.filter(|n| !n.name.is_empty())
            .map(|n| (n.id, n.name))
            .collect()
    }
}

#[derive(Deserialize)]
struct Ringing {
    rings: Vec<Ring>,
}

#[async_trait]
impl Ringer for SessionRinger {
    async fn read(&self, said: &str) -> Result<Reading, RingerError> {
        ask("Read", &(said,)).await
    }
    async fn say(&self, said: &str) -> Result<u32, RingerError> {
        // Never twice: the first one may have been set.
        let reply = change("Say", &(said,)).await?;
        reply.body().deserialize().map_err(|_| RingerError::Lost)
    }
    async fn state(&self) -> Result<State, RingerError> {
        ask("State", &()).await
    }
    async fn names(&self) -> Result<HashMap<u32, String>, RingerError> {
        ask("State", &()).await.map(Names::by_number)
    }
    async fn ringing(&self) -> Result<Vec<Ring>, RingerError> {
        ask("Ringing", &()).await.map(|r: Ringing| r.rings)
    }
    async fn snoozed(&self) -> Result<Vec<Snoozed>, RingerError> {
        ask("Snoozed", &()).await
    }
    async fn stop(&self, ring: u32) -> Result<(), RingerError> {
        change("Answer", &(ring, "stop")).await.map(|_| ())
    }
    async fn snooze(&self, ring: u32) -> Result<(), RingerError> {
        change("Answer", &(ring, "snooze")).await.map(|_| ())
    }
    async fn stop_snooze(&self, alarm: u32) -> Result<(), RingerError> {
        change("StopSnooze", &(alarm,)).await.map(|_| ())
    }
    async fn switch_off(&self, alarm: u32) -> Result<(), RingerError> {
        change("SwitchAlarm", &(alarm, false)).await.map(|_| ())
    }
    async fn stop_timer(&self, timer: u32) -> Result<(), RingerError> {
        change("StopTimer", &(timer,)).await.map(|_| ())
    }
}

/// A question, answered in JSON. Without an answer nothing has happened.
async fn ask<T: DeserializeOwned>(
    method: &str,
    args: &(impl Serialize + DynamicType + Sync),
) -> Result<T, RingerError> {
    let reply = call(method, args, ANSWER_WITHIN)
        .await
        .map_err(|e| match e {
            RingerError::Lost => RingerError::NotThere,
            e => e,
        })?;
    let said: Option<String> = reply.body().deserialize().ok();
    said.and_then(|said| serde_json::from_str(&said).ok())
        .ok_or(RingerError::NotThere)
}

async fn change(
    method: &str,
    args: &(impl Serialize + DynamicType + Sync),
) -> Result<Message, RingerError> {
    call(method, args, DONE_WITHIN).await
}

async fn call(
    method: &str,
    args: &(impl Serialize + DynamicType + Sync),
    within: Duration,
) -> Result<Message, RingerError> {
    // Without a bus nobody was asked.
    let Ok(Ok(conn)) = timeout(within, Connection::session()).await else {
        return Err(RingerError::NotThere);
    };
    let reply = conn.call_method(Some(NAME), PATH, Some(NAME), method, args);
    match timeout(within, reply).await {
        Ok(Ok(reply)) => Ok(reply),
        Ok(Err(zbus::Error::MethodError(name, words, _))) => Err(refusal(name.as_str(), words)),
        Ok(Err(_)) | Err(_) => Err(RingerError::Lost),
    }
}

/// What an error that came as the answer means.
fn refusal(name: &str, words: Option<String>) -> RingerError {
    match (name.strip_prefix("org.freedesktop.DBus.Error."), words) {
        (Some("InvalidArgs"), Some(words)) => RingerError::NotUnderstood(words),
        (Some("Failed"), Some(words)) => RingerError::Refused(words),
        // It was asked, and then it went away or took too long.
        (Some("NoReply" | "Disconnected" | "Timeout" | "TimedOut"), _) => RingerError::Lost,
        // There is none, it can't be started, or it is an older one.
        _ => RingerError::NotThere,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::ClockKind;

    const STATE: &str = include_str!("../../tests/data/ringer/state.json");

    /// The ringer's own tests keep these files as it writes them.
    #[test]
    fn what_the_ringer_says_is_read() {
        fn read<T: DeserializeOwned>(said: &str) -> T {
            serde_json::from_str(said).expect("as the ringer says it")
        }
        let state: State = read(STATE);
        assert_eq!((state.alarms[0].id, state.timers[0].id), (3, 6));
        let ringing: Ringing = read(include_str!("../../tests/data/ringer/ringing.json"));
        let kinds: Vec<ClockKind> = ringing.rings.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, [ClockKind::Alarm, ClockKind::Timer]);
        let snoozed: Vec<Snoozed> = read(include_str!("../../tests/data/ringer/snoozed.json"));
        assert_eq!(snoozed[0].when, "Snoozed until 7:10");
        let reading: Reading = read(include_str!("../../tests/data/ringer/reading.json"));
        assert!(reading.alarm && reading.when == "Weekdays");
    }

    #[test]
    fn names_are_read_by_number() {
        let names = serde_json::from_str::<Names>(STATE).expect("a state");
        let mut names: Vec<(u32, String)> = names.by_number().into_iter().collect();
        names.sort();
        assert_eq!(names, [(3, "Dr Ramanathan".into()), (6, "Biryani".into())]);
    }

    #[test]
    fn an_error_says_whether_something_may_have_changed() {
        let means = |name: &str| refusal(&format!("org.freedesktop.DBus.Error.{name}"), None);
        for gone in [
            "ServiceUnknown",
            "NameHasNoOwner",
            "Spawn.ChildExited",
            "UnknownMethod",
            "AccessDenied",
        ] {
            assert_eq!(means(gone), RingerError::NotThere, "{gone}");
        }
        for lost in ["NoReply", "Disconnected", "Timeout"] {
            assert_eq!(means(lost), RingerError::Lost, "{lost}");
        }
        let words = || Some("That time has already passed.".to_owned());
        assert_eq!(
            refusal("org.freedesktop.DBus.Error.Failed", words()),
            RingerError::Refused(words().unwrap())
        );
        assert_eq!(
            refusal("org.freedesktop.DBus.Error.InvalidArgs", words()),
            RingerError::NotUnderstood(words().unwrap())
        );
        assert_eq!(
            refusal("org.freedesktop.systemd1.NoSuchUnit", words()),
            RingerError::NotThere
        );
    }
}
