use crate::library::{Library, Track};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mix {
    RecentlyAdded,
    OnRepeat,
    Focus,
    Evening,
    Workout,
    Tamil,
    Hindi,
}

const FOCUS_GENRES: &[&str] = &[
    "classical",
    "ambient",
    "instrumental",
    "lo-fi",
    "lofi",
    "soundtrack",
];
const EVENING_BLOCKED: &[&str] = &["metal", "hardcore"];

fn genre_has(t: &Track, words: &[&str]) -> bool {
    let g = t.genre.to_lowercase();
    words.iter().any(|w| g.contains(w))
}

fn lang_is(lang: &str, genre: &str, names: &[&str], codes: &[&str]) -> bool {
    let l = lang.trim().to_lowercase();
    let g = genre.to_lowercase();
    names.iter().any(|n| l.contains(n) || g.contains(n)) || codes.iter().any(|c| l == *c)
}

/// Rule-based, local, no model. Ties break on newest-added, then id.
pub fn build_mix(lib: &Library, m: Mix, limit: usize) -> Vec<Track> {
    let mut rows = lib.all_with_language();
    rows.retain(|(t, lang)| match m {
        Mix::RecentlyAdded => true,
        Mix::OnRepeat => t.plays > 0,
        Mix::Focus => genre_has(t, FOCUS_GENRES) || t.bpm.is_some_and(|b| b <= 100),
        Mix::Evening => t.bpm.is_some_and(|b| b <= 110) && !genre_has(t, EVENING_BLOCKED),
        Mix::Workout => t.bpm.is_some_and(|b| b >= 125),
        Mix::Tamil => lang_is(lang, &t.genre, &["tamil", "kollywood"], &["ta", "tam"]),
        Mix::Hindi => lang_is(lang, &t.genre, &["hindi", "bollywood"], &["hi", "hin"]),
    });
    rows.sort_by(|(a, _), (b, _)| {
        let primary = match m {
            Mix::OnRepeat => b.plays.cmp(&a.plays),
            _ => std::cmp::Ordering::Equal,
        };
        primary
            .then(b.added_unix.cmp(&a.added_unix))
            .then(a.id.cmp(&b.id))
    });
    rows.into_iter().map(|(t, _)| t).take(limit).collect()
}
