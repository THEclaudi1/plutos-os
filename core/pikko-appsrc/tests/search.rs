use pikko_appsrc::{AppEntry, AppRef, Source, parse_appstream, search};
use std::path::Path;

fn e(id: &str, name: &str, summary: &str, cat: &str) -> AppEntry {
    let mut x = AppEntry::new(AppRef::parse(Source::Flatpak, id).unwrap(), name, summary);
    x.categories = vec![cat.to_string()];
    x
}

#[test]
fn search_ranks_prefix_before_summary() {
    let all = vec![
        e(
            "com.example.Planner",
            "Planner",
            "A calculator-friendly planner",
            "Office",
        ),
        e(
            "com.example.SciCalc",
            "Scientific Calculator",
            "Graphs",
            "Math",
        ),
        e(
            "org.gnome.Calculator",
            "Calculator",
            "Arithmetic",
            "Utility",
        ),
        e("org.x.Other", "Other", "nothing", "Graphics"),
    ];
    let r = search(&all, "CALC", 10);
    let names: Vec<_> = r.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, ["Calculator", "Scientific Calculator", "Planner"]);
    assert_eq!(search(&all, "calc", 2).len(), 2);
    assert_eq!(search(&all, "graphics", 10)[0].name, "Other"); // category last tier
    assert!(search(&all, "   ", 10).is_empty());
    assert!(search(&all, "zzz", 10).is_empty());
}

#[test]
fn stable_within_a_tier() {
    let all = vec![
        e("org.a.One", "Photo One", "", "X"),
        e("org.a.Two", "Photo Two", "", "X"),
        e("org.a.Three", "Photo Three", "", "X"),
    ];
    let r = search(&all, "photo", 10);
    assert_eq!(r[0].name, "Photo One");
    assert_eq!(r[2].name, "Photo Three");
}

#[test]
fn tamil_query_matches_tamil_name() {
    let all = parse_appstream(
        include_str!("fixtures/appstream.xml"),
        Path::new("/i"),
        Source::Flatpak,
    );
    let r = search(&all, "\u{0ba4}\u{0bae}\u{0bbf}\u{0bb4}\u{0bcd}", 10);
    assert!(!r.is_empty());
    assert_eq!(r[0].app.id, "in.pikko.Ezhuthu");
    let h = search(&all, "\u{0939}\u{093f}\u{0902}\u{0926}\u{0940}", 10);
    assert_eq!(h[0].app.id, "in.pikko.Sampadak");
}
