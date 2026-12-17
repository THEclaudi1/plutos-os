//! The chime and the sound level, with the rig's stand-ins for `pw-play` and `wpctl`
//! (`desktop/docker/rig/audio`, python). Linux only, like the programs they stand for.
#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use pikko_ringer::sound::{Sound, Tools, Want};
use tempfile::TempDir;
use uuid::Uuid;

const BOOT: Uuid = Uuid::from_u128(1);

/// A computer with two outputs. The stand-ins are links, so each test has its own.
struct Computer(TempDir);

impl Computer {
    fn new(volume: &str, muted: bool) -> Computer {
        let c = Computer(tempfile::tempdir().expect("a folder"));
        let audio = Path::new(env!("CARGO_MANIFEST_DIR")).join("../docker/rig/audio");
        for tool in ["pw-play", "wpctl"] {
            symlink(
                audio.join(tool).canonicalize().expect("there"),
                c.path(tool),
            )
            .expect("linked");
        }
        c.write("wpctl.volume", volume);
        if muted {
            c.write("wpctl.muted", "");
        }
        c
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.path(name), text).expect("written");
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap_or_default()
    }

    fn ringer(&self) -> Sound {
        let tools = Tools {
            play: self.path("pw-play"),
            ctl: self.path("wpctl"),
            chime: PathBuf::from("/usr/share/pikko/sounds/chime.wav"),
        };
        Sound::start(tools, self.path("clock"), BOOT)
    }

    /// The level of an output: its volume, and "muted" while it is.
    fn level(&self, end: &str) -> String {
        let volume = self.read(&format!("wpctl.volume{end}"));
        let muted = self.path(&format!("wpctl.muted{end}")).exists();
        format!("{}{}", volume.trim(), if muted { " muted" } else { "" })
    }

    fn note(&self) -> bool {
        self.path("clock/sound.json").exists()
    }

    /// How loud each chime was started.
    fn chimes(&self) -> Vec<f64> {
        self.read("pw-play.calls")
            .lines()
            .map(|l| {
                let args: Vec<String> = serde_json::from_str(l).expect("arguments");
                args[1].parse().expect("a volume")
            })
            .collect()
    }

    fn wait(&self, what: &str, is: impl Fn(&Computer) -> bool) {
        let end = Instant::now() + Duration::from_secs(8);
        while !is(self) {
            assert!(
                Instant::now() < end,
                "waited for: {what}\n{}{}level {} note {}",
                self.read("wpctl.calls"),
                self.read("pw-play.calls"),
                self.level(""),
                self.note()
            );
            sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn an_alarm_turns_a_muted_sound_up_and_puts_it_back() {
    let c = Computer::new("0.40", true);
    let sound = c.ringer();
    sound.want(Want::Alarm);
    c.wait("the sound is up", |c| c.level("") == "0.50");
    c.wait("the first chime", |c| !c.chimes().is_empty());
    assert!(c.note(), "what it was is written down");
    sound.want(Want::Nothing);
    c.wait("it is as it was", |c| {
        c.level("") == "0.40 muted" && !c.note()
    });
}

#[test]
fn a_low_sound_too_and_also_when_the_ringer_is_stopped() {
    let c = Computer::new("0.10", false);
    let sound = c.ringer();
    sound.want(Want::Alarm);
    c.wait("the sound is up", |c| c.level("") == "0.50");
    drop(sound);
    assert_eq!(c.level(""), "0.10");
    assert!(!c.note());
}

#[test]
fn a_sound_that_is_heard_is_left_alone() {
    let c = Computer::new("0.35", false);
    let sound = c.ringer();
    sound.want(Want::Alarm);
    c.wait("the first chime", |c| !c.chimes().is_empty());
    drop(sound);
    assert_eq!(c.level(""), "0.35");
    assert!(!c.read("wpctl.calls").contains("set-"), "nothing was set");
}

#[test]
fn a_timer_changes_nothing() {
    let c = Computer::new("0.40", true);
    let sound = c.ringer();
    sound.want(Want::Timer);
    c.wait("the first chime", |c| !c.chimes().is_empty());
    drop(sound);
    assert_eq!(c.level(""), "0.40 muted");
    assert!(!c.read("wpctl.calls").contains("set-"), "nothing was set");
}

#[test]
fn when_the_alarm_stops_and_a_timer_goes_on_the_level_is_back() {
    let c = Computer::new("0.40", true);
    let sound = c.ringer();
    sound.want(Want::Timer);
    c.wait("the timer's chime", |c| c.chimes().len() == 1);
    sound.want(Want::Alarm);
    c.wait("the alarm's chime", |c| c.chimes().len() == 2);
    assert_eq!(c.level(""), "0.50");
    assert!(c.chimes()[1] < 0.07, "the alarm begins quietly");
    sound.want(Want::Timer);
    c.wait("it is as it was", |c| {
        c.level("") == "0.40 muted" && !c.note()
    });
}

#[test]
fn what_someone_changed_while_it_rang_stays() {
    for (volume, muted, stays) in [("0.55", false, "0.55"), ("0.50", true, "0.50 muted")] {
        let c = Computer::new("0.20", false);
        let sound = c.ringer();
        sound.want(Want::Alarm);
        c.wait("the sound is up", |c| c.level("") == "0.50");
        c.wait("the first chime", |c| !c.chimes().is_empty());
        c.write("wpctl.volume", volume);
        if muted {
            c.write("wpctl.muted", "");
        }
        c.wait("the next chime", |c| c.chimes().len() == 2);
        assert_eq!(c.level(""), stays, "it isn't turned up again");
        drop(sound);
        assert_eq!(c.level(""), stays);
        assert!(!c.note());
    }
}

/// Some sound cards know only steps, so 50% reads as 51% or 48%. Nobody changed it.
#[test]
fn a_level_that_the_sound_card_rounds_is_put_back() {
    for rounded in ["0.51", "0.48"] {
        let c = Computer::new("0.20", false);
        let sound = c.ringer();
        sound.want(Want::Alarm);
        c.wait("the sound is up", |c| c.level("") == "0.50" && c.note());
        c.wait("the first chime", |c| !c.chimes().is_empty());
        c.write("wpctl.volume", rounded);
        drop(sound);
        assert_eq!(c.level(""), "0.20", "{rounded}");
    }
}

/// The alarm comes right after the computer starts.
#[test]
fn a_sound_system_that_starts_late_is_turned_up_too() {
    let c = Computer::new("0.40", true);
    c.write("wpctl.down", "");
    c.write("pw-play.fails", "");
    let sound = c.ringer();
    sound.want(Want::Alarm);
    c.wait("a chime that failed", |c| !c.chimes().is_empty());
    assert_eq!(c.level(""), "0.40 muted");
    for name in ["wpctl.down", "pw-play.fails"] {
        fs::remove_file(c.path(name)).expect("there");
    }
    c.wait("the sound is up", |c| c.level("") == "0.50");
    sound.want(Want::Nothing);
    c.wait("it is as it was", |c| {
        c.level("") == "0.40 muted" && !c.note()
    });
}

/// Headphones are connected while it rings: the speakers that were turned up are the ones put
/// back.
#[test]
fn the_output_that_was_turned_up_is_the_one_put_back() {
    let c = Computer::new("0.40", true);
    c.write("wpctl.volume.61", "0.50");
    let sound = c.ringer();
    sound.want(Want::Alarm);
    c.wait("the sound is up", |c| c.level("") == "0.50");
    c.wait("the first chime", |c| !c.chimes().is_empty());
    c.write("wpctl.default", "61");
    drop(sound);
    assert_eq!(c.level(""), "0.40 muted");
    assert_eq!(c.level(".61"), "0.50", "the headphones are left alone");
}

/// The headphones are taken off, and the speakers were muted for the night.
#[test]
fn an_output_that_takes_over_is_turned_up_too() {
    let c = Computer::new("0.80", false);
    c.write("wpctl.volume.61", "0.60");
    c.write("wpctl.muted.61", "");
    let sound = c.ringer();
    sound.want(Want::Alarm);
    c.wait("the first chime", |c| !c.chimes().is_empty());
    c.write("wpctl.default", "61");
    c.wait("the speakers are up", |c| c.level(".61") == "0.50");
    drop(sound);
    assert_eq!(c.level(".61"), "0.60 muted");
    assert_eq!(c.level(""), "0.80");
    assert!(!c.note());
}

/// What was turned up last time is gone, so its level can't be put back.
#[test]
fn an_output_that_is_gone_doesnt_keep_the_next_alarm_silent() {
    let c = Computer::new("0.40", true);
    fs::create_dir(c.path("clock")).expect("made");
    c.write(
        "clock/sound.json",
        &format!(r#"{{"output":"99","boot":"{BOOT}","was":{{"percent":20,"muted":false}}}}"#),
    );
    let sound = c.ringer();
    sound.want(Want::Alarm);
    c.wait("the sound is up", |c| c.level("") == "0.50");
    drop(sound);
    assert_eq!(c.level(""), "0.40 muted");
    assert!(!c.note());
}

#[test]
fn a_level_left_by_a_crash_is_put_back() {
    // By its number, or by "the default" when the computer started again since.
    for (boot, output) in [(1, "57"), (2, "42")] {
        let c = Computer::new("0.50", false);
        fs::create_dir(c.path("clock")).expect("made");
        c.write(
            "clock/sound.json",
            &format!(
                r#"{{"output":"{output}","boot":"{}","was":{{"percent":40,"muted":true}}}}"#,
                Uuid::from_u128(boot)
            ),
        );
        // The sound system starts a little after the ringer.
        c.write("wpctl.down", "");
        let sound = c.ringer();
        c.wait("it was asked", |c| !c.read("wpctl.calls").is_empty());
        assert!(c.note(), "and the note is kept while it doesn't answer");
        fs::remove_file(c.path("wpctl.down")).expect("there");
        c.wait("it is as it was", |c| {
            c.level("") == "0.40 muted" && !c.note()
        });
        drop(sound);
    }
}

/// And when the alarm is still due after the crash, what it was before is what counts.
#[test]
fn ringing_again_after_a_crash_remembers_the_first_level() {
    let c = Computer::new("0.40", true);
    let sound = c.ringer();
    sound.want(Want::Alarm);
    c.wait("the sound is up", |c| c.level("") == "0.50" && c.note());
    // As good as `kill -9`: this one never puts it back.
    std::mem::forget(sound);
    let again = c.ringer();
    again.want(Want::Alarm);
    c.wait("it went down and up again", |c| {
        c.read("wpctl.calls").matches("set-volume").count() >= 3
    });
    c.wait("the sound is up", |c| c.level("") == "0.50" && c.note());
    drop(again);
    assert_eq!(c.level(""), "0.40 muted");
}

#[test]
fn it_grows_and_stops_at_once() {
    let c = Computer::new("0.80", false);
    let sound = c.ringer();
    sound.want(Want::Alarm);
    c.wait("the second chime", |c| c.chimes().len() == 2);
    let chimes = c.chimes();
    assert!((chimes[0] - 0.063).abs() < 0.002, "{chimes:?}");
    assert!(chimes[1] > chimes[0] * 1.2, "{chimes:?}");
    let began = Instant::now();
    drop(sound);
    assert!(
        began.elapsed() < Duration::from_secs(1),
        "the chime isn't played to its end"
    );
}

#[test]
fn without_a_sound_card_it_tries_once_a_second() {
    let c = Computer::new("0.80", false);
    c.write("pw-play.fails", "");
    let sound = c.ringer();
    sound.want(Want::Timer);
    sleep(Duration::from_millis(2500));
    drop(sound);
    let n = c.chimes().len();
    assert!((2..=3).contains(&n), "{n} in two and a half seconds");
}

#[test]
fn hear_it_plays_the_chime_once_as_an_alarm_is_heard() {
    let c = Computer::new("0.40", true);
    let sound = c.ringer();
    sound.want(Want::Sample);
    c.wait("the sound is up", |c| c.level("") == "0.50");
    c.wait("the chime", |c| c.chimes() == [1.0]);
    // The ringer says what rings after every look, also while it plays.
    sound.want(Want::Nothing);
    sound.want(Want::Sample);
    c.wait("it ends by itself", |c| {
        c.level("") == "0.40 muted" && !c.note()
    });
    assert_eq!(c.chimes(), [1.0], "once");
    sound.want(Want::Sample);
    c.wait("and again, when asked again", |c| c.chimes().len() == 2);
}

#[test]
fn hear_it_never_gets_in_the_way_of_what_rings() {
    let c = Computer::new("0.60", false);
    let sound = c.ringer();
    sound.want(Want::Alarm);
    c.wait("the first chime", |c| !c.chimes().is_empty());
    sound.want(Want::Sample);
    c.wait("the second chime", |c| c.chimes().len() == 2);
    let chimes = c.chimes();
    assert!(
        chimes.iter().all(|gain| *gain < 0.2),
        "the alarm's: {chimes:?}"
    );
    // The other way round, the alarm doesn't wait for the sample to end.
    sound.want(Want::Nothing);
    sound.want(Want::Sample);
    c.wait("the sample", |c| c.chimes().last() == Some(&1.0));
    let sampled = Instant::now();
    sound.want(Want::Alarm);
    c.wait("the alarm's chime", |c| {
        c.chimes().last().is_some_and(|gain| *gain < 0.1)
    });
    assert!(sampled.elapsed() < Duration::from_secs(2));
}
