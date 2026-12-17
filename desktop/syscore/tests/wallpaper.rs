use chrono::NaiveTime;
use pikko_syscore::wallpaper::*;

fn t(h: u32, m: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).unwrap()
}

#[test]
fn time_of_day_names() {
    let sun = Some((t(6, 10), t(16, 50)));
    assert_eq!(time_of_day(t(5, 30), sun), "dawn");
    assert_eq!(time_of_day(t(12, 0), sun), "sunrise");
    assert_eq!(time_of_day(t(16, 30), sun), "monsoon");
    assert_eq!(time_of_day(t(21, 0), sun), "night");
    assert_eq!(time_of_day(t(2, 0), sun), "night");
}

#[test]
fn slideshow_index_is_stable_across_restarts() {
    assert_eq!(
        slideshow_index(5, 30, 1_800_000),
        slideshow_index(5, 30, 1_800_000)
    );
    assert_eq!(slideshow_index(5, 30, 60 * 30 * 7), Some(2));
    assert_eq!(slideshow_index(0, 30, 1000), None);
    assert_eq!(slideshow_index(3, 0, 1000), None);
}

#[test]
fn resolve_photo_mode_returns_photo() {
    let r = resolve(
        WallpaperMode::Photo,
        "dawn",
        "/home/a/p.jpg",
        &[],
        30,
        0,
        None,
        t(12, 0),
    );
    assert_eq!(r, Source::Photo("/home/a/p.jpg".into()));
    let r = resolve(
        WallpaperMode::Bundled,
        "dawn",
        "/p.jpg",
        &[],
        30,
        0,
        None,
        t(12, 0),
    );
    assert_eq!(r, Source::Bundled("dawn".into()));
    let r = resolve(
        WallpaperMode::TimeOfDay,
        "dawn",
        "",
        &[],
        30,
        0,
        None,
        t(12, 0),
    );
    assert_eq!(r, Source::Bundled("sunrise".into()));
    let show = vec!["/a.jpg".to_string(), "/b.jpg".to_string()];
    let r = resolve(
        WallpaperMode::Slideshow,
        "dawn",
        "",
        &show,
        1,
        60,
        None,
        t(12, 0),
    );
    assert_eq!(r, Source::Photo("/b.jpg".into()));
    let r = resolve(
        WallpaperMode::Slideshow,
        "night",
        "",
        &[],
        1,
        60,
        None,
        t(12, 0),
    );
    assert_eq!(r, Source::Bundled("night".into()));
}
