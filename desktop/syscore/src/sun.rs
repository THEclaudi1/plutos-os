//! Sunrise and sunset from a time zone's coordinates. No network and no
//! location service: the zone's position comes from tzdata's `zone1970.tab`.
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use chrono_tz::Tz;
use sunrise::{Coordinates, SolarDay, SolarEvent};

/// Parse one ISO 6709 half (`+DDMM`, `+DDMMSS`, `+DDDMM`, `+DDDMMSS`).
fn iso6709_part(s: &str, deg_digits: usize) -> Option<f64> {
    let sign = match s.chars().next()? {
        '+' => 1.0,
        '-' => -1.0,
        _ => return None,
    };
    let d = &s[1..];
    if !d.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let rest = d.len().checked_sub(deg_digits)?;
    if rest != 2 && rest != 4 {
        return None;
    }
    let deg: f64 = d[..deg_digits].parse().ok()?;
    let min: f64 = d[deg_digits..deg_digits + 2].parse().ok()?;
    let sec: f64 = if rest == 4 {
        d[deg_digits + 2..].parse().ok()?
    } else {
        0.0
    };
    if min >= 60.0 || sec >= 60.0 {
        return None;
    }
    Some(sign * (deg + min / 60.0 + sec / 3600.0))
}

fn iso6709(s: &str) -> Option<(f64, f64)> {
    let i = s[1..].find(['+', '-'])? + 1;
    let (lat, lon) = s.split_at(i);
    let (lat, lon) = (iso6709_part(lat, 2)?, iso6709_part(lon, 3)?);
    (lat.abs() <= 90.0 && lon.abs() <= 180.0).then_some((lat, lon))
}

/// Latitude and longitude of `zone` (e.g. `Asia/Kolkata`) from the text of
/// tzdata's `zone1970.tab`.
pub fn coords_for_zone(zone1970_tab: &str, zone: &str) -> Option<(f64, f64)> {
    zone1970_tab
        .lines()
        .filter(|l| !l.starts_with('#'))
        .find_map(|l| {
            let mut cols = l.split('\t');
            let _countries = cols.next()?;
            let pos = cols.next()?;
            (cols.next()? == zone).then(|| iso6709(pos)).flatten()
        })
}

/// Local sunrise and sunset on `date`; `None` in polar day or night.
pub fn sun_times(lat: f64, lon: f64, date: NaiveDate, tz: Tz) -> Option<(NaiveTime, NaiveTime)> {
    let day = SolarDay::new(Coordinates::new(lat, lon)?, date);
    let local = |e| day.event_time(e).map(|t| t.with_timezone(&tz).time());
    Some((local(SolarEvent::Sunrise)?, local(SolarEvent::Sunset)?))
}

/// The wall clock in `zone` at `now`, and that day's sunrise and sunset
/// there (from `zone1970_tab`); the sun times are `None` when the zone has
/// no entry in the table or has no sunrise or sunset that day. `None` when
/// `zone` is not a time zone name.
pub fn zone_clock(
    zone: &str,
    zone1970_tab: &str,
    now: DateTime<Utc>,
) -> Option<(NaiveTime, Option<(NaiveTime, NaiveTime)>)> {
    let tz: Tz = zone.trim().parse().ok()?;
    let local = now.with_timezone(&tz);
    let sun = coords_for_zone(zone1970_tab, zone.trim())
        .and_then(|(lat, lon)| sun_times(lat, lon, local.date_naive(), tz));
    Some((local.time(), sun))
}
