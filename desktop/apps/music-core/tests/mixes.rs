mod common;
use common::*;
use pikko_music_core::{Library, Mix, build_mix};

fn add(lib: &Library, name: &str, genre: &str, bpm: Option<u16>, lang: &str, added: i64) {
    let mut t = track(&format!("{name}.mp3"), name);
    t.genre = genre.into();
    t.bpm = bpm;
    t.added_unix = added;
    lib.insert_track(&t, lang).unwrap();
}
fn names(v: Vec<pikko_music_core::Track>) -> Vec<String> {
    v.into_iter().map(|t| t.title).collect()
}

#[test]
fn focus_mix_uses_genre_or_slow_bpm() {
    let lib = Library::open_in_memory().unwrap();
    add(&lib, "classic", "Classical", Some(140), "", 1);
    add(&lib, "slow", "Pop", Some(100), "", 2);
    add(&lib, "lofi", "Lo-Fi Beats", None, "", 3);
    add(&lib, "fast", "Pop", Some(101), "", 4);
    add(&lib, "unknown", "Pop", None, "", 5);
    let mut got = names(build_mix(&lib, Mix::Focus, 10));
    got.sort();
    assert_eq!(got, ["classic", "lofi", "slow"]);
    assert_eq!(build_mix(&lib, Mix::Focus, 2).len(), 2);
}

#[test]
fn workout_mix_needs_bpm_125() {
    let lib = Library::open_in_memory().unwrap();
    add(&lib, "a124", "Pop", Some(124), "", 1);
    add(&lib, "a125", "Pop", Some(125), "", 2);
    add(&lib, "nobpm", "Pop", None, "", 3);
    assert_eq!(names(build_mix(&lib, Mix::Workout, 10)), ["a125"]);
}

#[test]
fn evening_mix_excludes_metal_and_fast() {
    let lib = Library::open_in_memory().unwrap();
    add(&lib, "calm", "Jazz", Some(110), "", 1);
    add(&lib, "metal", "Black Metal", Some(80), "", 2);
    add(&lib, "hc", "Hardcore", Some(90), "", 3);
    add(&lib, "fast", "Jazz", Some(111), "", 4);
    assert_eq!(names(build_mix(&lib, Mix::Evening, 10)), ["calm"]);
}

#[test]
fn recently_added_orders_newest_first() {
    let lib = Library::open_in_memory().unwrap();
    add(&lib, "old", "", None, "", 1);
    add(&lib, "new", "", None, "", 9);
    assert_eq!(
        names(build_mix(&lib, Mix::RecentlyAdded, 10)),
        ["new", "old"]
    );
}

#[test]
fn tamil_and_hindi_mixes_use_genre_or_language_tag() {
    let lib = Library::open_in_memory().unwrap();
    add(&lib, "t1", "Tamil Film", None, "", 1);
    add(&lib, "t2", "Pop", None, "tam", 2);
    add(&lib, "h1", "Bollywood", None, "", 3);
    add(&lib, "h2", "Pop", None, "Hindi", 4);
    add(&lib, "e1", "Pop", None, "eng", 5);
    let mut t = names(build_mix(&lib, Mix::Tamil, 10));
    t.sort();
    let mut h = names(build_mix(&lib, Mix::Hindi, 10));
    h.sort();
    assert_eq!(t, ["t1", "t2"]);
    assert_eq!(h, ["h1", "h2"]);
}
