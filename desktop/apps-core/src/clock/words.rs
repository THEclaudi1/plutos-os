//! What alarms and timers are called, and the sentences about them. Clock, the assistant, the
//! desktop and the lock screen all get them from `pikko-ringer`, so they always say the same.

use chrono::{DateTime, TimeZone, Timelike, Utc};

use super::keeper::{Missed, What, Why};

/// "7:00" or "15:20"; with `h12` "7:00 AM" or "3:20 PM".
pub fn time(hour: u8, minute: u8, h12: bool) -> String {
    if !h12 {
        return format!("{hour}:{minute:02}");
    }
    let half = if hour < 12 { "AM" } else { "PM" };
    let hour = match hour % 12 {
        0 => 12,
        h => h,
    };
    format!("{hour}:{minute:02} {half}")
}

/// [`time`] for a moment, as the clock on the wall shows it.
pub fn time_of<Z: TimeZone>(at: DateTime<Utc>, h12: bool, zone: &Z) -> String {
    let local = at.with_timezone(zone);
    // An hour is under 24 and a minute under 60.
    time(local.hour() as u8, local.minute() as u8, h12)
}

fn count(n: u64, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

/// How long from now, rounded up to whole minutes: "1 minute", "9 hours 12 minutes", "2 days 3
/// hours".
pub fn span(ms: u64) -> String {
    let minutes = ms.div_ceil(60_000).max(1);
    let (days, hours, rest) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    let parts = if days > 0 {
        [(days, "day"), (hours, "hour")]
    } else {
        [(hours, "hour"), (rest, "minute")]
    };
    join(parts.map(|(n, unit)| (n > 0).then(|| count(n, unit))))
}

/// How a timer is called by its length: "10 minute", "1 hour 30 minute", "45 second".
pub fn length(seconds: u32) -> String {
    let (hours, minutes, rest) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    join(
        [(hours, "hour"), (minutes, "minute"), (rest, "second")]
            .map(|(n, unit)| (n > 0).then(|| format!("{n} {unit}"))),
    )
}

fn join<const N: usize>(parts: [Option<String>; N]) -> String {
    parts.into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// What rings, without its name: all that the lock screen is ever told.
pub fn label(what: &What) -> String {
    match what {
        What::Alarm { .. } => "Alarm".to_owned(),
        What::Timer { length_s } => format!("{} timer", length(*length_s)),
        What::File => "Clock".to_owned(),
    }
}

/// The quiet card's sentence. Without a name, since the lock screen shows it too.
pub fn missed<Z: TimeZone>(m: &Missed, h12: bool, zone: &Z) -> String {
    match (&m.what, m.why) {
        (What::Alarm { hour, minute }, Why::NoAnswer) => {
            format!("You missed the {} alarm.", time(*hour, *minute, h12))
        }
        (What::Alarm { hour, minute }, Why::Moved) => format!(
            "Your {} alarm didn't ring. The clock was moved past it.",
            time(*hour, *minute, h12)
        ),
        (What::Alarm { hour, minute }, _) => format!(
            "Your {} alarm didn't ring. The computer was asleep or off.",
            time(*hour, *minute, h12)
        ),
        (What::Timer { .. }, _) => format!(
            "Your {} ended at {}.",
            label(&m.what),
            time_of(m.due, h12, zone)
        ),
        (What::File, _) => "Your alarms couldn't be read. Please set them again.".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::keeper::Source;
    use chrono_tz::Asia::Kolkata;

    #[test]
    fn times_in_24_and_12_hours() {
        for (hour, minute, h24, h12) in [
            (7, 0, "7:00", "7:00 AM"),
            (15, 20, "15:20", "3:20 PM"),
            (0, 5, "0:05", "12:05 AM"),
            (12, 0, "12:00", "12:00 PM"),
            (23, 59, "23:59", "11:59 PM"),
        ] {
            assert_eq!(time(hour, minute, false), h24);
            assert_eq!(time(hour, minute, true), h12);
        }
    }

    #[test]
    fn how_long_from_now() {
        for (ms, words) in [
            (0, "1 minute"),
            (60_000, "1 minute"),
            (60_001, "2 minutes"),
            (45 * 60_000, "45 minutes"),
            (60 * 60_000, "1 hour"),
            ((9 * 60 + 12) * 60_000, "9 hours 12 minutes"),
            (61 * 60_000, "1 hour 1 minute"),
            (24 * 60 * 60_000, "1 day"),
            ((2 * 24 + 3) * 60 * 60_000 + 59 * 60_000, "2 days 3 hours"),
        ] {
            assert_eq!(span(ms), words, "{ms}");
        }
    }

    #[test]
    fn a_timer_is_called_by_its_length() {
        for (seconds, words) in [
            (45, "45 second timer"),
            (60, "1 minute timer"),
            (600, "10 minute timer"),
            (90, "1 minute 30 second timer"),
            (5400, "1 hour 30 minute timer"),
            (86_400, "24 hour timer"),
        ] {
            assert_eq!(label(&What::Timer { length_s: seconds }), words);
        }
        assert_eq!(label(&What::Alarm { hour: 7, minute: 0 }), "Alarm");
    }

    #[test]
    fn what_was_missed() {
        let miss = |what, why| Missed {
            id: 1,
            source: Source::Alarm(1),
            what,
            // 15:20 in Kolkata.
            due: Utc.with_ymd_and_hms(2026, 12, 17, 9, 50, 0).unwrap(),
            why,
        };
        let alarm = What::Alarm { hour: 7, minute: 0 };
        let timer = What::Timer { length_s: 600 };
        for (m, h24, h12) in [
            (
                miss(alarm, Why::NoAnswer),
                "You missed the 7:00 alarm.",
                "You missed the 7:00 AM alarm.",
            ),
            (
                miss(alarm, Why::Off),
                "Your 7:00 alarm didn't ring. The computer was asleep or off.",
                "Your 7:00 AM alarm didn't ring. The computer was asleep or off.",
            ),
            (
                miss(alarm, Why::Moved),
                "Your 7:00 alarm didn't ring. The clock was moved past it.",
                "Your 7:00 AM alarm didn't ring. The clock was moved past it.",
            ),
            (
                miss(timer, Why::NoAnswer),
                "Your 10 minute timer ended at 15:20.",
                "Your 10 minute timer ended at 3:20 PM.",
            ),
            (
                miss(What::File, Why::Lost),
                "Your alarms couldn't be read. Please set them again.",
                "Your alarms couldn't be read. Please set them again.",
            ),
        ] {
            assert_eq!(missed(&m, false, &Kolkata), h24);
            assert_eq!(missed(&m, true, &Kolkata), h12);
        }
    }
}
