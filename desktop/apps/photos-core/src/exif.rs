//! Capture time, orientation and GPS from a file's EXIF block. Anything odd is ignored, never fatal.
use std::io::BufReader;
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct ExifInfo {
    pub taken_unix: Option<i64>,
    pub orientation: u8,
    pub lat_lon: Option<(f32, f32)>,
}

impl Default for ExifInfo {
    fn default() -> Self {
        ExifInfo {
            taken_unix: None,
            orientation: 1,
            lat_lon: None,
        }
    }
}

/// Days since 1970-01-01 for a civil date (proleptic Gregorian).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_year(unix: i64) -> i64 {
    let z = unix.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    yoe + era * 400 + if m <= 2 { 1 } else { 0 }
}

/// "YYYY:MM:DD HH:MM:SS" read as UTC (EXIF carries no zone here).
fn parse_datetime(s: &str) -> Option<i64> {
    let b = s.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let (date, time) = b.split_once(' ')?;
    let mut d = date.split(':').map(|x| x.parse::<i64>().ok());
    let (y, mo, da) = (d.next()??, d.next()??, d.next()??);
    let mut t = time.split(':').map(|x| x.parse::<i64>().ok());
    let (h, mi, se) = (t.next()??, t.next()??, t.next()??);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&da) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    Some(days_from_civil(y, mo, da) * 86_400 + h * 3600 + mi * 60 + se)
}

/// Capture time rule: EXIF time unless its year is before 1990 or after the current year + 1.
pub fn resolve_taken(exif: Option<i64>, mtime: i64, now: i64) -> i64 {
    match exif {
        Some(t) if (1990..=civil_year(now) + 1).contains(&civil_year(t)) => t,
        _ => mtime,
    }
}

fn dms(field: &exif::Field) -> Option<f64> {
    if let exif::Value::Rational(v) = &field.value
        && v.len() >= 3
        && v.iter().take(3).all(|r| r.denom != 0)
    {
        return Some(v[0].to_f64() + v[1].to_f64() / 60.0 + v[2].to_f64() / 3600.0);
    }
    None
}

fn ascii_first(field: &exif::Field) -> Option<u8> {
    if let exif::Value::Ascii(v) = &field.value {
        return v.first().and_then(|s| s.first()).copied();
    }
    None
}

/// Read what is there; a missing, damaged or odd block gives the defaults.
pub fn read_exif(path: &Path) -> ExifInfo {
    let mut out = ExifInfo::default();
    let Ok(f) = std::fs::File::open(path) else {
        return out;
    };
    let Ok(ex) = exif::Reader::new().read_from_container(&mut BufReader::new(f)) else {
        return out;
    };
    if let Some(f) = ex.get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)
        && let exif::Value::Ascii(v) = &f.value
        && let Some(s) = v.first().and_then(|b| std::str::from_utf8(b).ok())
    {
        out.taken_unix = parse_datetime(s);
    }
    if let Some(f) = ex.get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        && let Some(o) = f.value.get_uint(0)
        && (1..=8).contains(&o)
    {
        out.orientation = o as u8;
    }
    let g = |t, ii| ex.get_field(t, ii);
    if let (Some(la), Some(lar), Some(lo), Some(lor)) = (
        g(exif::Tag::GPSLatitude, exif::In::PRIMARY),
        g(exif::Tag::GPSLatitudeRef, exif::In::PRIMARY),
        g(exif::Tag::GPSLongitude, exif::In::PRIMARY),
        g(exif::Tag::GPSLongitudeRef, exif::In::PRIMARY),
    ) && let (Some(mut lat), Some(mut lon)) = (dms(la), dms(lo))
    {
        if ascii_first(lar) == Some(b'S') {
            lat = -lat;
        }
        if ascii_first(lor) == Some(b'W') {
            lon = -lon;
        }
        let valid = lat.abs() <= 90.0 && lon.abs() <= 180.0;
        // (0, 0) is a camera's "no fix" value, not a place
        if valid && !(lat == 0.0 && lon == 0.0) {
            out.lat_lon = Some((lat as f32, lon as f32));
        }
    }
    out
}
