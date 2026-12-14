use pikko_appsrc::{AppEntry, AppRef, Source, merge};

const NOW: i64 = 1_800_000_000;
const DAY: i64 = 86_400;

fn mk(
    source: Source,
    id: &str,
    name: &str,
    ap: Option<&str>,
    verified: bool,
    age_days: Option<i64>,
) -> AppEntry {
    let mut x = AppEntry::new(AppRef::parse(source, id).unwrap(), name, "");
    x.appstream_id = ap.map(String::from);
    x.verified = verified;
    x.updated_unix = age_days.map(|d| NOW - d * DAY);
    x
}

#[test]
fn same_app_in_three_sources_is_one_row_with_a_default() {
    let rows = merge(
        vec![
            mk(Source::Snap, "firefox", "Firefox", None, false, Some(10)),
            mk(
                Source::Flatpak,
                "org.mozilla.firefox",
                "Firefox",
                Some("org.mozilla.firefox"),
                false,
                Some(10),
            ),
            mk(Source::Apt, "firefox", "Firefox", None, false, Some(10)),
        ],
        NOW,
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].default.app.source, Source::Apt);
    let others: Vec<_> = rows[0].others.iter().map(|o| o.app.source).collect();
    assert_eq!(others, vec![Source::Flatpak, Source::Snap]);
}

#[test]
fn stale_unverified_snap_loses_to_verified_flathub() {
    let rows = merge(
        vec![
            mk(Source::Snap, "gimp", "GIMP", None, false, Some(800)),
            mk(
                Source::Flatpak,
                "org.gimp.GIMP",
                "GIMP",
                None,
                true,
                Some(30),
            ),
        ],
        NOW,
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].default.app.source, Source::Flatpak);
    assert_eq!(rows[0].others[0].app.source, Source::Snap);
}

#[test]
fn tie_prefers_apt_then_flatpak_then_snap() {
    // apt gets +3 for the archive; flatpak verified gets +3 as well: tie goes to apt
    let rows = merge(
        vec![
            mk(Source::Snap, "krita", "Krita", None, true, Some(10)),
            mk(
                Source::Flatpak,
                "org.kde.krita",
                "Krita",
                None,
                true,
                Some(10),
            ),
            mk(Source::Apt, "krita", "Krita", None, false, Some(10)),
        ],
        NOW,
    );
    assert_eq!(rows[0].default.app.source, Source::Apt);
    let others: Vec<_> = rows[0].others.iter().map(|o| o.app.source).collect();
    assert_eq!(others, vec![Source::Flatpak, Source::Snap]);
    // flatpak vs snap, same score: flatpak first
    let rows = merge(
        vec![
            mk(Source::Snap, "krita", "Krita", None, true, Some(10)),
            mk(
                Source::Flatpak,
                "org.kde.krita",
                "Krita",
                None,
                true,
                Some(10),
            ),
        ],
        NOW,
    );
    assert_eq!(rows[0].default.app.source, Source::Flatpak);
}

#[test]
fn recency_bands_score() {
    // 400 days old apt (3) vs verified fresh flatpak (3+2+1=6)
    let rows = merge(
        vec![
            mk(Source::Apt, "vlc", "VLC", None, false, Some(400)),
            mk(
                Source::Flatpak,
                "org.videolan.VLC",
                "VLC",
                None,
                true,
                Some(30),
            ),
        ],
        NOW,
    );
    assert_eq!(rows[0].default.app.source, Source::Flatpak);
    // 200 days (+2) unverified flatpak = 2 < apt 3
    let rows = merge(
        vec![
            mk(Source::Apt, "vlc", "VLC", None, false, None),
            mk(
                Source::Flatpak,
                "org.videolan.VLC",
                "VLC",
                None,
                false,
                Some(200),
            ),
        ],
        NOW,
    );
    assert_eq!(rows[0].default.app.source, Source::Apt);
}

#[test]
fn same_name_in_one_source_is_never_merged() {
    let rows = merge(
        vec![
            mk(Source::Flatpak, "org.a.Notes", "Notes", None, false, None),
            mk(Source::Flatpak, "org.b.Notes", "Notes", None, false, None),
        ],
        NOW,
    );
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.others.is_empty()));
    // even with an equal appstream id
    let rows = merge(
        vec![
            mk(
                Source::Flatpak,
                "org.a.Notes",
                "Notes",
                Some("same.id"),
                false,
                None,
            ),
            mk(
                Source::Flatpak,
                "org.b.Notes",
                "Notes",
                Some("same.id"),
                false,
                None,
            ),
        ],
        NOW,
    );
    assert_eq!(rows.len(), 2);
}

#[test]
fn different_apps_with_one_name_stay_separate_when_appstream_ids_differ() {
    let rows = merge(
        vec![
            mk(
                Source::Flatpak,
                "org.a.Notes",
                "Notes",
                Some("org.a.Notes"),
                false,
                None,
            ),
            mk(
                Source::Snap,
                "notes",
                "Notes",
                Some("org.b.Notes"),
                false,
                None,
            ),
        ],
        NOW,
    );
    assert_eq!(rows.len(), 2);
}

#[test]
fn equal_appstream_id_merges_even_when_names_differ_and_rows_keep_input_order() {
    let rows = merge(
        vec![
            mk(Source::Apt, "zeta", "Zeta App", None, false, None),
            mk(
                Source::Flatpak,
                "org.x.One",
                "One",
                Some("org.x.One"),
                false,
                None,
            ),
            mk(
                Source::Snap,
                "uno",
                "Uno (snap)",
                Some("org.x.One"),
                false,
                None,
            ),
        ],
        NOW,
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].default.name, "Zeta App");
    assert_eq!(rows[1].default.app.source, Source::Flatpak);
    assert_eq!(rows[1].others.len(), 1);
}

#[test]
fn names_match_ignoring_case_and_punctuation() {
    let rows = merge(
        vec![
            mk(Source::Apt, "vlc", "VLC media-player", None, false, None),
            mk(
                Source::Flatpak,
                "org.videolan.VLC",
                "vlc Media Player!",
                None,
                false,
                None,
            ),
        ],
        NOW,
    );
    assert_eq!(rows.len(), 1);
}
