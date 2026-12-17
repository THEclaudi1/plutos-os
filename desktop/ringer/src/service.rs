//! What `pikko-ringer` knows, and `org.pikkoos.Ringer1`, through which others ask and answer.
//!
//! A change is on the disk before the caller hears that it was made; if it can't be written it is
//! taken back and the caller is told. Stopping a sound is the exception: it always works.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chrono::{Local, NaiveDate, Utc};
use pikko_apps_core::clock::keeper::{
    AlarmEdit, Answer, Book, Keeper, Machine, Refusal, Ring, Sentence, What,
};
use pikko_apps_core::clock::phrases::{Asked, NotClear, understand};
use pikko_apps_core::clock::{Days, Now, words};
use pikko_bridge::{MissedView, RingKind, RingView, RingingView};
use rustix::time::{ClockId, clock_gettime};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zbus::fdo;
use zbus::object_server::SignalEmitter;

use crate::sound::Want;
use crate::store::Store;
use crate::{NAME, PATH};

pub const NOT_SAVED: &str = "Plutos couldn't save that. The disk may be full.";

/// Goes on while the computer sleeps. (Elsewhere than on Linux only tests run.)
#[cfg(target_os = "linux")]
const SINCE_START: ClockId = ClockId::Boottime;
#[cfg(not(target_os = "linux"))]
const SINCE_START: ClockId = ClockId::Monotonic;

/// Why the waiting ends early.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    /// Something was changed, or the computer woke up.
    Look,
    /// Somebody wants to hear what an alarm is like.
    Hear,
    Quit,
}

/// What one look at the clock came to.
#[derive(Debug)]
pub struct Look {
    /// Others have to hear about it.
    pub changed: bool,
    pub want: Want,
    /// How long until the next one.
    pub wait: Duration,
}

/// The alarms and timers, with the file they are kept in and the real clock.
pub struct Desk {
    boot: Uuid,
    inner: Mutex<Inner>,
    wake: Sender<Wake>,
}

struct Inner {
    keeper: Keeper,
    store: Store,
    /// What the file holds.
    saved: Book,
    machine: Machine,
    /// What others were last told about.
    told: Option<(Book, Vec<Ring>, Machine)>,
}

impl Inner {
    fn save(&mut self) -> io::Result<()> {
        if *self.keeper.book() != self.saved {
            self.store.save(self.keeper.book())?;
            self.saved = self.keeper.book().clone();
        }
        Ok(())
    }
}

/// Everything Clock and the assistant show, names included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub sentence: Sentence,
    /// By the time of the day.
    pub alarms: Vec<AlarmState>,
    /// In the order they were started.
    pub timers: Vec<TimerState>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlarmState {
    pub id: u32,
    pub hour: u8,
    pub minute: u8,
    /// "7:00", or "7:00 AM".
    pub time: String,
    /// "Weekdays", "Tomorrow" or "Snoozed until 7:10".
    pub when: String,
    pub days: Days,
    pub date: Option<NaiveDate>,
    pub name: String,
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerState {
    pub id: u32,
    pub name: String,
    /// "10 minute timer".
    pub label: String,
    /// "Ready at 15:20", or "Paused".
    pub when: String,
    pub paused: bool,
    pub length_s: u32,
    pub left_ms: u64,
}

/// An alarm that will ring again in a few minutes. Without its name: the lock screen's assistant may
/// ask for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnoozedAlarm {
    pub id: u32,
    /// "7:00", or "7:00 AM".
    pub title: String,
    /// "Snoozed until 7:10".
    pub when: String,
}

impl Desk {
    /// Reads what was kept in `dir`. `wake` ends the wait after a change.
    pub fn open(dir: PathBuf, wake: Sender<Wake>) -> Desk {
        let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .ok()
            .and_then(|id| id.trim().parse().ok())
            .unwrap_or_else(Uuid::new_v4);
        let store = Store::at(dir);
        let book = store.load(&now(boot));
        // A file that had to be set aside is gone, and the book says so: it differs from an empty
        // one and is written at the first look.
        let saved = if book.missed.iter().any(|m| m.what == What::File) {
            Book::default()
        } else {
            book.clone()
        };
        Desk {
            boot,
            inner: Mutex::new(Inner {
                keeper: Keeper::new(book),
                store,
                saved,
                machine: Machine::default(),
                told: None,
            }),
            wake,
        }
    }

    /// Which start of the computer this is.
    pub fn boot(&self) -> Uuid {
        self.boot
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Looks at the clock: what is due rings, and what rang long enough was missed.
    pub fn look(&self) -> Look {
        let mut d = self.lock();
        let now = now(self.boot);
        d.keeper.look(&now, &Local);
        if let Err(e) = d.save() {
            // It is tried again at the next look. Until then this one knows better than the file.
            eprintln!("pikko-ringer: the alarms can't be saved: {e}");
        }
        let changed = d.told.as_ref().is_none_or(|(book, rings, machine)| {
            book != d.keeper.book() || rings != d.keeper.rings() || *machine != d.machine
        });
        if changed {
            let told = (
                d.keeper.book().clone(),
                d.keeper.rings().to_vec(),
                d.machine,
            );
            d.told = Some(told);
        }
        Look {
            changed,
            want: match d.keeper.alarm_rings() {
                None => Want::Nothing,
                Some(false) => Want::Timer,
                Some(true) => Want::Alarm,
            },
            wait: Duration::from_millis(d.keeper.wait_ms(&now, &Local)),
        }
    }

    /// Makes a change, unless it is refused or can't be written down.
    fn change<T>(&self, f: impl FnOnce(&mut Keeper, &Now) -> Result<T, Refusal>) -> fdo::Result<T> {
        let mut d = self.lock();
        let before = d.keeper.clone();
        let done = f(&mut d.keeper, &now(self.boot))
            .map_err(|why| fdo::Error::Failed(why.words().to_owned()));
        if done.is_ok()
            && let Err(e) = d.save()
        {
            eprintln!("pikko-ringer: a change can't be saved: {e}");
            d.keeper = before;
            return Err(fdo::Error::Failed(NOT_SAVED.to_owned()));
        }
        drop(d);
        self.again();
        done
    }

    /// Makes a change that mustn't fail: the sound has to stop, also on a full disk.
    fn quieten(&self, f: impl FnOnce(&mut Keeper, &Now) -> Result<(), Refusal>) -> fdo::Result<()> {
        let mut d = self.lock();
        let done = f(&mut d.keeper, &now(self.boot));
        drop(d);
        self.again();
        match done {
            // Two screens may both have the button.
            Ok(()) | Err(Refusal::NotThere) => Ok(()),
            Err(why) => Err(fdo::Error::Failed(why.words().to_owned())),
        }
    }

    /// The waiting thread looks again: it saves, tells others and sets the sound.
    fn again(&self) {
        let _ = self.wake.send(Wake::Look);
    }

    fn state(&self) -> State {
        let d = self.lock();
        let (now, h12) = (now(self.boot), d.machine.h12);
        let book = d.keeper.book();
        let mut alarms: Vec<AlarmState> = book
            .alarms
            .iter()
            .map(|a| AlarmState {
                id: a.id,
                hour: a.hour,
                minute: a.minute,
                time: words::time(a.hour, a.minute, h12),
                when: words::when(a, &now, h12, &Local),
                days: a.days,
                date: a.date,
                name: a.name.clone(),
                on: a.on,
            })
            .collect();
        alarms.sort_by_key(|a| (a.hour, a.minute, a.id));
        let timers = book.timers.iter().map(|t| TimerState {
            id: t.id,
            name: t.name.clone(),
            label: words::label(&What::Timer {
                length_s: t.length_s,
            }),
            when: words::ready(t, &now, h12, &Local),
            paused: t.ends.is_none(),
            length_s: t.length_s,
            left_ms: t
                .ends
                .map_or(t.left_ms, |m| u64::try_from(m.left_ms(&now)).unwrap_or(0)),
        });
        State {
            sentence: d.keeper.sentence(d.machine, &now, &Local),
            alarms,
            timers: timers.collect(),
        }
    }

    fn snoozed(&self) -> Vec<SnoozedAlarm> {
        let d = self.lock();
        let (now, h12) = (now(self.boot), d.machine.h12);
        let snoozed = d.keeper.snoozed(&now).map(|a| SnoozedAlarm {
            id: a.id,
            title: words::time(a.hour, a.minute, h12),
            when: words::when(a, &now, h12, &Local),
        });
        snoozed.collect()
    }

    /// What rings and what was missed. Never with a name.
    fn ringing(&self) -> RingingView {
        let d = self.lock();
        let h12 = d.machine.h12;
        RingingView {
            rings: d
                .keeper
                .rings()
                .iter()
                .map(|r| RingView {
                    id: r.id,
                    kind: if r.is_alarm() {
                        RingKind::Alarm
                    } else {
                        RingKind::Timer
                    },
                    // A snoozed alarm keeps its own time.
                    time: match r.what {
                        What::Alarm { hour, minute } => words::time(hour, minute, h12),
                        _ => words::time_of(r.due, h12, &Local),
                    },
                    label: words::label(&r.what),
                    name: None,
                    // For the assistant: two alarms can have the same time.
                    alarm: match r.source {
                        pikko_apps_core::clock::keeper::Source::Alarm(id) => Some(id),
                        _ => None,
                    },
                })
                .collect(),
            missed: d
                .keeper
                .book()
                .missed
                .iter()
                .map(|m| MissedView {
                    id: m.id,
                    text: words::missed(m, h12, &Local),
                })
                .collect(),
        }
    }
}

fn now(boot: Uuid) -> Now {
    let up = clock_gettime(SINCE_START);
    Now {
        wall: Utc::now(),
        boot,
        up_ms: up.tv_sec as u64 * 1000 + up.tv_nsec as u64 / 1_000_000,
    }
}

/// What `said` asks for, or why it isn't clear: in words for the person, and as `InvalidArgs` when
/// the sentence is for somebody else.
fn understood(said: &str, now: &Now, h12: bool) -> fdo::Result<Asked> {
    understand(said, h12, now.wall, &Local).map_err(|why| {
        let words = why.words().to_owned();
        match why {
            NotClear::Unknown => fdo::Error::InvalidArgs(words),
            NotClear::NoonOrMidnight => fdo::Error::Failed(words),
        }
    })
}

fn json(value: &impl Serialize) -> fdo::Result<String> {
    serde_json::to_string(value).map_err(|e| fdo::Error::Failed(e.to_string()))
}

/// The bus object.
pub struct Ringer(Arc<Desk>);

// Plain comments: a doc comment would end up in the description on the bus.
#[zbus::interface(name = "org.pikkoos.Ringer1")]
impl Ringer {
    // [`State`] as JSON.
    fn state(&self) -> fdo::Result<String> {
        json(&self.0.state())
    }

    // [`RingingView`] as JSON, without any name: the lock screen asks for this one only.
    fn ringing(&self) -> fdo::Result<String> {
        json(&self.0.ringing())
    }

    // The name of what rings, empty when it has none.
    fn name(&self, ring: u32) -> String {
        let d = self.0.lock();
        d.keeper.name(ring).unwrap_or_default().to_owned()
    }

    // Makes or changes an alarm, an [`AlarmEdit`] as JSON; its id.
    fn set_alarm(&self, edit: &str) -> fdo::Result<u32> {
        let edit: AlarmEdit = serde_json::from_str(edit)
            .map_err(|e| fdo::Error::InvalidArgs(format!("not an alarm: {e}")))?;
        self.0.change(|k, now| k.set_alarm(edit, now, &Local))
    }

    fn switch_alarm(&self, id: u32, on: bool) -> fdo::Result<()> {
        self.0.change(|k, now| k.switch_alarm(id, on, now, &Local))
    }

    fn delete_alarm(&self, id: u32) -> fdo::Result<()> {
        self.0.change(|k, now| k.delete_alarm(id, now))
    }

    fn start_timer(&self, seconds: u32, name: &str) -> fdo::Result<u32> {
        self.0.change(|k, now| k.start_timer(seconds, name, now))
    }

    fn pause_timer(&self, id: u32) -> fdo::Result<()> {
        self.0.change(|k, now| k.pause_timer(id, now))
    }

    fn resume_timer(&self, id: u32) -> fdo::Result<()> {
        self.0.change(|k, now| k.resume_timer(id, now))
    }

    fn stop_timer(&self, id: u32) -> fdo::Result<()> {
        self.0.change(|k, now| k.stop_timer(id, now))
    }

    // Undo, for the alarm or timer that was deleted last.
    fn put_back(&self, id: u32) -> fdo::Result<()> {
        self.0.change(|k, now| k.put_back(id, now))
    }

    // Does what a typed sentence asks for; the id of the alarm or timer. One that isn't understood
    // is `InvalidArgs`, so the assistant can go on to something else.
    fn say(&self, said: &str) -> fdo::Result<u32> {
        let h12 = self.0.lock().machine.h12;
        let asked = understood(said, &now(self.0.boot), h12)?;
        self.0.change(|k, now| match asked {
            Asked::Alarm(edit) => k.set_alarm(edit, now, &Local),
            Asked::Timer { seconds, name } => k.start_timer(seconds, &name, now),
        })
    }

    // What `Say` would do with a sentence, a [`words::Reading`] as JSON. Nothing is done, and a name
    // in the sentence isn't repeated.
    fn read(&self, said: &str) -> fdo::Result<String> {
        let h12 = self.0.lock().machine.h12;
        let now = now(self.0.boot);
        let asked = understood(said, &now, h12)?;
        json(&words::reading(&asked, &now, h12, &Local))
    }

    // The alarms that were snoozed and will ring again, [`SnoozedAlarm`]s as JSON.
    fn snoozed(&self) -> fdo::Result<String> {
        json(&self.0.snoozed())
    }

    // Stop, for an alarm that is snoozed.
    fn stop_snooze(&self, id: u32) -> fdo::Result<()> {
        self.0.quieten(|k, now| k.stop_snooze(id, now))
    }

    // Plays the chime once, as loud as an alarm gets.
    fn hear(&self) {
        let _ = self.0.wake.send(Wake::Hear);
    }

    // `how`: "stop", "snooze" or "add_minute".
    fn answer(&self, ring: u32, how: &str) -> fdo::Result<()> {
        let answer = match how {
            "stop" => Answer::Stop,
            "snooze" => Answer::Snooze,
            "add_minute" => Answer::AddMinute,
            _ => return Err(fdo::Error::InvalidArgs("not an answer".to_owned())),
        };
        self.0.quieten(|k, now| k.answer(ring, answer, now))
    }

    // OK on the quiet card, for the ones it showed.
    fn dismiss(&self, missed: Vec<u32>) -> fdo::Result<()> {
        self.0.quieten(|k, _| {
            k.dismiss(&missed);
            Ok(())
        })
    }

    // Whether the computer should stay awake for what is coming.
    fn keep_awake(&self, on_battery: bool) -> bool {
        let d = self.0.lock();
        d.keeper.keep_awake(on_battery, &now(self.0.boot), &Local)
    }

    // What the desktop knows about this computer; the sentences follow it.
    fn set_machine(&self, h12: bool, battery_sleeps: bool, lid_sleeps: bool) {
        self.0.lock().machine = Machine {
            h12,
            battery_sleeps,
            lid_sleeps,
        };
        self.0.again();
    }

    // Something in here is different now.
    #[zbus(signal)]
    pub async fn changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

/// Answers on the session bus from now on. An error when another one does already: two would write
/// the same file. (Unless told otherwise, zbus takes the name away from whoever has it.)
pub async fn serve(desk: Arc<Desk>) -> zbus::Result<SignalEmitter<'static>> {
    let conn = zbus::connection::Builder::session()
        .name(NAME)
        .allow_name_replacements(false)
        .replace_existing_names(false)
        .serve_at(PATH, Ringer(desk))
        .build()
        .await?;
    SignalEmitter::new(&conn, PATH).map(SignalEmitter::into_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::collections::BTreeSet;
    use std::sync::mpsc::channel;
    use std::thread::sleep;

    /// A ringer with nothing in it, without a bus.
    fn ringer() -> (tempfile::TempDir, Ringer) {
        let dir = tempfile::tempdir().expect("a folder");
        let (wake, _) = channel();
        let desk = Desk::open(dir.path().to_path_buf(), wake);
        (dir, Ringer(Arc::new(desk)))
    }

    fn value(json: fdo::Result<String>) -> Value {
        serde_json::from_str(&json.expect("an answer")).expect("JSON")
    }

    #[test]
    fn a_sentence_is_read_without_doing_it() {
        let (_dir, r) = ringer();
        let read = |said| value(r.read(said));
        let weekdays = read("wake me at 7 every weekday for Dr Rao");
        assert_eq!(weekdays["alarm"], true);
        assert_eq!(weekdays["title"], "7:00");
        assert_eq!(weekdays["when"], "Weekdays");
        assert!(!weekdays.to_string().contains("Rao"));
        assert_eq!(read("10 minutes for Dr Rao")["title"], "10 minute timer");
        assert!(r.0.state().alarms.is_empty() && r.0.state().timers.is_empty());

        // It refuses what `Say` refuses, in the same way.
        r.set_machine(true, false, false);
        assert_eq!(read("wake me at 7")["title"], "7:00 AM");
        for said in ["yoga", "wake me at 12", "wake me every other monday at 7"] {
            let (read, say) = (r.read(said).unwrap_err(), r.say(said).unwrap_err());
            assert_eq!(read.to_string(), say.to_string(), "{said}");
            let for_others = matches!(read, fdo::Error::InvalidArgs(_));
            assert_eq!(for_others, said != "wake me at 12", "{said}");
            assert_eq!(for_others, matches!(say, fdo::Error::InvalidArgs(_)));
        }
    }

    /// The same fields with the same kinds of values. Null may stand for anything.
    fn same_shape(at: &str, ours: &Value, theirs: &Value) {
        match (ours, theirs) {
            (Value::Null, _) | (_, Value::Null) => {}
            (Value::Object(a), Value::Object(b)) => {
                let fields = |v: &serde_json::Map<String, Value>| -> BTreeSet<String> {
                    v.keys().cloned().collect()
                };
                assert_eq!(fields(a), fields(b), "the fields of {at}");
                for (key, value) in a {
                    same_shape(&format!("{at}.{key}"), value, &b[key]);
                }
            }
            (Value::Array(a), Value::Array(b)) => {
                assert!(!a.is_empty() && !b.is_empty(), "nothing to compare in {at}");
                for value in b {
                    same_shape(at, &a[0], value);
                }
            }
            (a, b) => assert_eq!(
                std::mem::discriminant(a),
                std::mem::discriminant(b),
                "{at}: {a} and {b}"
            ),
        }
    }

    /// The assistant is built apart from this and reads the JSON by itself. Its tests
    /// (`core/pikko-agent/tests/clock.rs`) use these same files.
    #[test]
    fn the_assistant_reads_what_is_said_here() {
        let file = |text: &str| serde_json::from_str::<Value>(text).expect("JSON");
        let (_dir, r) = ringer();
        r.say("wake me at 7 every weekday for Dr Rao").unwrap();
        let timer = r.start_timer(1, "Rice").unwrap();
        same_shape(
            "state",
            &value(r.state()),
            &file(include_str!(
                "../../../core/pikko-agent/tests/data/ringer/state.json"
            )),
        );
        same_shape(
            "reading",
            &value(r.read("wake me at 7")),
            &file(include_str!(
                "../../../core/pikko-agent/tests/data/ringer/reading.json"
            )),
        );
        let snoozed = SnoozedAlarm {
            id: 3,
            title: "7:00".to_owned(),
            when: "Snoozed until 7:10".to_owned(),
        };
        same_shape(
            "snoozed",
            &value(json(&[snoozed])),
            &file(include_str!(
                "../../../core/pikko-agent/tests/data/ringer/snoozed.json"
            )),
        );
        assert_eq!(value(r.snoozed()), Value::Array(vec![]));

        sleep(Duration::from_millis(1100));
        assert!(r.0.look().changed);
        let ringing = value(r.ringing());
        let theirs = file(include_str!(
            "../../../core/pikko-agent/tests/data/ringer/ringing.json"
        ));
        same_shape("rings", &ringing["rings"], &theirs["rings"]);
        assert_eq!(ringing["rings"][0]["kind"], "timer");
        assert_eq!(theirs["rings"][0]["kind"], "alarm");
        r.stop_timer(timer).unwrap();
        assert_eq!(value(r.ringing())["rings"], Value::Array(vec![]));
        // Nothing to stop is no error: the card may have been quicker.
        assert!(r.stop_snooze(99).is_ok());
    }
}
