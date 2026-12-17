use chrono::NaiveTime;
use pikko_syscore::schedule::*;
use std::time::Duration;

fn t(h: u32, m: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).unwrap()
}

#[test]
fn sleep_after_picks_by_power_source() {
    assert_eq!(
        sleep_after(false, 30, 10),
        Some(Duration::from_secs(30 * 60))
    );
    assert_eq!(
        sleep_after(true, 30, 10),
        Some(Duration::from_secs(10 * 60))
    );
    assert_eq!(sleep_after(false, 0, 10), None);
    assert_eq!(sleep_after(true, 30, 0), None);
}

#[test]
fn custom_night_light_wraps_midnight() {
    let f = |now| night_light_on(NightMode::Custom, t(22, 0), t(7, 0), None, now, false);
    assert!(f(t(23, 30)));
    assert!(!f(t(12, 0)));
    assert!(f(t(6, 59)));
    assert!(!f(t(7, 0)));
    assert!(f(t(22, 0)));
}

#[test]
fn sunset_mode_without_sun_data_is_off() {
    assert!(!night_light_on(
        NightMode::Sunset,
        t(0, 0),
        t(0, 0),
        None,
        t(23, 0),
        true
    ));
    let sun = Some((t(6, 10), t(16, 50)));
    assert!(night_light_on(
        NightMode::Sunset,
        t(0, 0),
        t(0, 0),
        sun,
        t(20, 0),
        false
    ));
    assert!(night_light_on(
        NightMode::Sunset,
        t(0, 0),
        t(0, 0),
        sun,
        t(5, 0),
        false
    ));
    assert!(!night_light_on(
        NightMode::Sunset,
        t(0, 0),
        t(0, 0),
        sun,
        t(12, 0),
        false
    ));
}

#[test]
fn manual_follows_the_switch() {
    assert!(night_light_on(
        NightMode::Manual,
        t(22, 0),
        t(7, 0),
        None,
        t(12, 0),
        true
    ));
    assert!(!night_light_on(
        NightMode::Manual,
        t(22, 0),
        t(7, 0),
        None,
        t(23, 0),
        false
    ));
}

#[test]
fn auto_scheme_dark_after_sunset_light_at_noon() {
    let sun = Some((t(6, 10), t(16, 50)));
    assert_eq!(
        scheme_for(SchemeMode::Auto, sun, t(20, 0)),
        Some(ColorScheme::Dark)
    );
    assert_eq!(
        scheme_for(SchemeMode::Auto, sun, t(12, 0)),
        Some(ColorScheme::Light)
    );
    assert_eq!(
        scheme_for(SchemeMode::Auto, None, t(20, 0)),
        Some(ColorScheme::Dark)
    );
    assert_eq!(
        scheme_for(SchemeMode::Auto, None, t(12, 0)),
        Some(ColorScheme::Light)
    );
    assert_eq!(
        scheme_for(SchemeMode::Auto, None, t(6, 59)),
        Some(ColorScheme::Dark)
    );
    assert_eq!(
        scheme_for(SchemeMode::Auto, None, t(7, 0)),
        Some(ColorScheme::Light)
    );
    assert_eq!(
        scheme_for(SchemeMode::Light, sun, t(20, 0)),
        Some(ColorScheme::Light)
    );
    assert_eq!(
        scheme_for(SchemeMode::Dark, sun, t(12, 0)),
        Some(ColorScheme::Dark)
    );
}

#[test]
fn follow_never_changes_scheme() {
    for h in 0..24 {
        assert_eq!(
            scheme_for(SchemeMode::Follow, Some((t(6, 0), t(18, 0))), t(h, 0)),
            None
        );
    }
}
