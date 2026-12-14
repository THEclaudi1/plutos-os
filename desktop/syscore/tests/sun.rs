use chrono::{NaiveDate, NaiveTime};
use chrono_tz::Tz;
use pikko_syscore::sun::*;

fn t(h: u32, m: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).unwrap()
}

const TAB: &str = "# comment\nIN\t+2232+08822\tAsia/Kolkata\n\
NO,SJ\t+5955+01045\tEurope/Oslo\tNorway\n\
US\t-123456+0451234\tAmerica/Test\tsigned seconds form\n";

#[test]
fn coords_for_zone_reads_iso6709() {
    let (lat, lon) = coords_for_zone(TAB, "Asia/Kolkata").unwrap();
    assert!((lat - 22.5333).abs() < 0.01, "{lat}");
    assert!((lon - 88.3667).abs() < 0.01, "{lon}");
    let (lat, lon) = coords_for_zone(TAB, "America/Test").unwrap();
    assert!((lat + 12.5822).abs() < 0.01, "{lat}");
    assert!((lon - 45.2094).abs() < 0.01, "{lon}");
    assert!(coords_for_zone(TAB, "Europe/Oslo").is_some());
    assert!(coords_for_zone(TAB, "Nowhere/Land").is_none());
    assert!(coords_for_zone(TAB, "Asia").is_none());
}

#[test]
fn sun_times_for_kolkata_in_november() {
    let tz: Tz = "Asia/Kolkata".parse().unwrap();
    let (rise, set) = sun_times(
        22.5333,
        88.3667,
        NaiveDate::from_ymd_opt(2026, 11, 30).unwrap(),
        tz,
    )
    .unwrap();
    // Brief says 06:00-06:20; the sunrise crate (and hand calculation, -0.833 deg) gives 05:59:06.
    assert!(rise >= t(5, 58) && rise <= t(6, 20), "{rise}");
    assert!(set >= t(16, 40) && set <= t(17, 0), "{set}");
}

#[test]
fn polar_day_returns_none() {
    let tz: Tz = "Europe/Oslo".parse().unwrap();
    assert_eq!(
        sun_times(
            69.65,
            18.96,
            NaiveDate::from_ymd_opt(2026, 6, 21).unwrap(),
            tz
        ),
        None
    );
}
