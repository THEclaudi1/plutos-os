//! The command bar's All mode: ranking (prefix, then word start, then
//! subsequence; use count, then name), launch counts, recent files, the
//! bounded name search, the groups shown and the tokens that open them
//! (host-issued, valid for the latest results only).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pikko_bridge::{OpenWithApp, ResultAction, ResultKind, Surface};
use pikko_shell_core::launcher::{
    Act, Candidate, Command, Listed, MAX_PER_GROUP, MatchKind, NOT_OFFERED, ResultTokens,
    STALE_RESULTS, Setting, Sources, Target, all_groups, file_view, load_uses, match_kind,
    present_commands, rank, rank_files, record_use,
};
use pikko_shell_core::recent::{SearchBudget, name_search, name_search_stats, recent_files};

fn cand(id: &str, name: &str) -> Candidate {
    Candidate {
        id: id.into(),
        name: name.into(),
        keywords: vec![],
    }
}

fn ids(v: &[pikko_shell_core::launcher::Scored]) -> Vec<&str> {
    v.iter().map(|s| s.id.as_str()).collect()
}

/// A fresh, empty folder for one test.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pikko-launcher-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

// ------------------------------------------------------------- ranking

#[test]
fn prefix_beats_subsequence() {
    assert_eq!(match_kind("fire", "Firefox"), Some(MatchKind::Prefix));
    assert_eq!(
        match_kind("edit", "Text Editor"),
        Some(MatchKind::WordStart)
    );
    assert_eq!(match_kind("ffx", "Firefox"), Some(MatchKind::Subsequence));
    assert_eq!(match_kind("zz", "Firefox"), None);
    assert!(MatchKind::Prefix > MatchKind::WordStart);
    assert!(MatchKind::WordStart > MatchKind::Subsequence);

    let items = [
        cand("subseq.desktop", "Terminal Settings"), // t…e…s…t
        cand("word.desktop", "Run Tests"),
        cand("prefix.desktop", "TestApp"),
        cand("none.desktop", "Files"),
    ];
    let ranked = rank("test", &items, &HashMap::new());
    assert_eq!(
        ids(&ranked),
        ["prefix.desktop", "word.desktop", "subseq.desktop"]
    );
    // Use counts never lift a weaker match over a stronger one.
    let uses = HashMap::from([("subseq.desktop".to_owned(), 999)]);
    assert_eq!(
        ids(&rank("test", &items, &uses)),
        ["prefix.desktop", "word.desktop", "subseq.desktop"]
    );
}

#[test]
fn uses_break_ties() {
    let items = [
        cand("b.desktop", "Text Editor"),
        cand("a.desktop", "Terminal"),
        cand("c.desktop", "Tetris"),
    ];
    // All three are prefix matches for "te": the most used first, then by name.
    let uses = HashMap::from([("c.desktop".to_owned(), 5), ("b.desktop".to_owned(), 2)]);
    assert_eq!(
        ids(&rank("te", &items, &uses)),
        ["c.desktop", "b.desktop", "a.desktop"]
    );
    // No uses: by name.
    assert_eq!(
        ids(&rank("te", &items, &HashMap::new())),
        ["a.desktop", "c.desktop", "b.desktop"]
    );
    // An empty query lists everything, most used first.
    assert_eq!(
        ids(&rank("", &items, &uses)),
        ["c.desktop", "b.desktop", "a.desktop"]
    );
}

#[test]
fn keywords_match_too() {
    let items = [Candidate {
        id: "wifi".into(),
        name: "Wi-Fi".into(),
        keywords: vec!["wireless".into(), "network".into()],
    }];
    assert_eq!(ids(&rank("wifi", &items, &HashMap::new())), ["wifi"]);
    assert_eq!(ids(&rank("netw", &items, &HashMap::new())), ["wifi"]);
}

#[test]
fn launch_counts_round_trip_and_survive_damage() {
    let dir = scratch("counts");
    let file = dir.join("pikko/launch-counts.json");
    assert!(load_uses(&file).is_empty(), "no file yet");
    record_use(&file, "firefox.desktop").unwrap();
    record_use(&file, "firefox.desktop").unwrap();
    record_use(&file, "org.gnome.Nautilus.desktop").unwrap();
    let uses = load_uses(&file);
    assert_eq!(uses.get("firefox.desktop"), Some(&2));
    assert_eq!(uses.get("org.gnome.Nautilus.desktop"), Some(&1));
    fs::write(&file, "{not json").unwrap();
    assert!(load_uses(&file).is_empty(), "a damaged file counts as none");
    record_use(&file, "firefox.desktop").unwrap();
    assert_eq!(load_uses(&file).get("firefox.desktop"), Some(&1));
    let _ = fs::remove_dir_all(&dir);
}

/// Final review m4: the counts are written like the shell's other files
/// (`write_private`): a file planted at the temporary name is never
/// written through, and the file is the user's alone.
#[cfg(unix)]
#[test]
fn launch_counts_never_write_through_a_planted_link() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = scratch("counts-link");
    let file = dir.join("pikko/launch-counts.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let target = dir.join("elsewhere");
    fs::write(&target, "theirs").unwrap();
    symlink(&target, dir.join("pikko/.launch-counts.json.tmp")).unwrap();
    record_use(&file, "firefox.desktop").unwrap();
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        "theirs",
        "not written through"
    );
    assert_eq!(load_uses(&file).get("firefox.desktop"), Some(&1));
    let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "the user's alone");
    let _ = fs::remove_dir_all(&dir);
}

// --------------------------------------------------------------- files

#[test]
fn recent_files_are_newest_first_and_still_there() {
    let dir = scratch("recent");
    let a = dir.join("a report.txt");
    let b = dir.join("b&b.odt");
    fs::write(&a, "a").unwrap();
    fs::write(&b, "b").unwrap();
    let gone = dir.join("gone.txt");
    let href = |p: &Path| {
        format!("file://{}", p.display())
            .replace(' ', "%20")
            .replace('&', "&amp;")
    };
    let xbel = dir.join("recently-used.xbel");
    fs::write(
        &xbel,
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<xbel version="1.0" xmlns:bookmark="http://www.freedesktop.org/standards/desktop-bookmarks">
  <bookmark href="{}" added="2026-11-01T10:00:00Z" modified="2026-11-01T10:00:00Z" visited="2026-11-01T10:00:00Z"/>
  <bookmark href="{}" added="2026-11-02T10:00:00Z" modified="2026-11-29T10:00:00Z" visited="2026-11-29T10:00:00Z"/>
  <bookmark href="{}" added="2026-11-03T10:00:00Z" modified="2026-11-30T10:00:00Z" visited="2026-11-30T10:00:00Z"/>
  <bookmark href="https://example.com/x" added="2026-11-03T10:00:00Z" modified="2026-11-30T11:00:00Z" visited="2026-11-30T11:00:00Z"/>
</xbel>"#,
            href(&a),
            href(&b),
            href(&gone)
        ),
    )
    .unwrap();
    assert_eq!(recent_files(&xbel, 10), [b.clone(), a.clone()]);
    assert_eq!(recent_files(&xbel, 1), [b]);
    assert!(recent_files(&dir.join("missing.xbel"), 10).is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn name_search_respects_budget() {
    // 10,000 files, 100 per folder, two levels down.
    let home = scratch("budget");
    for d in 0..100 {
        let sub = home.join(format!("folder{d:03}")).join("inner");
        fs::create_dir_all(&sub).unwrap();
        for f in 0..100 {
            fs::write(sub.join(format!("file{d:03}-{f:03}.txt")), "").unwrap();
        }
    }
    let budget = SearchBudget {
        max_depth: 4,
        max_entries: 5000,
        max_time: Duration::from_millis(300),
    };
    assert_eq!(budget, SearchBudget::default());
    let started = Instant::now();
    let (found, stats) = name_search_stats(&home, "file099-050", budget);
    let took = started.elapsed();
    assert!(took < Duration::from_millis(400), "took {took:?}");
    assert!(stats.visited <= 5000, "visited {}", stats.visited);
    assert!(stats.stopped, "the budget ended it");
    assert!(found.len() <= 1);
    // A small budget stops early, every time.
    let (_, small) = name_search_stats(
        &home,
        "file",
        SearchBudget {
            max_entries: 50,
            ..budget
        },
    );
    assert!(small.visited <= 50, "visited {}", small.visited);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn name_search_skips_dot_folders_symlinks_and_deep_files() {
    let home = scratch("skips");
    let outside = scratch("skips-outside");
    fs::write(outside.join("secret-plan.txt"), "").unwrap();
    fs::create_dir_all(home.join(".hidden")).unwrap();
    fs::write(home.join(".hidden/plan-hidden.txt"), "").unwrap();
    fs::write(home.join(".plan-dotfile"), "").unwrap();
    fs::create_dir_all(home.join("Documents/a/b/c/d")).unwrap();
    fs::write(home.join("Documents/Plan.odt"), "").unwrap();
    fs::write(home.join("Documents/a/b/plan-depth4.txt"), "").unwrap();
    fs::write(home.join("Documents/a/b/c/plan-depth5.txt"), "").unwrap();
    std::os::unix::fs::symlink(&outside, home.join("Linked")).unwrap();
    std::os::unix::fs::symlink(outside.join("secret-plan.txt"), home.join("plan-link.txt"))
        .unwrap();
    let mut found = name_search(&home, "PLAN", SearchBudget::DEFAULT);
    found.sort();
    assert_eq!(
        found,
        [
            home.join("Documents/Plan.odt"),
            home.join("Documents/a/b/plan-depth4.txt"),
        ]
    );
    assert!(name_search(&home, "", SearchBudget::DEFAULT).is_empty());
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&outside);
}

#[test]
fn files_show_their_name_and_folder_as_plain_text() {
    let home = Path::new("/home/u");
    assert_eq!(
        file_view(Path::new("/home/u/Documents/notes.txt"), home),
        ("notes.txt".to_owned(), "~/Documents".to_owned())
    );
    assert_eq!(
        file_view(Path::new("/home/u/top.txt"), home),
        ("top.txt".to_owned(), "~".to_owned())
    );
    assert_eq!(
        file_view(Path::new("/srv/x\u{202e}gpj.exe"), home),
        ("xgpj.exe".to_owned(), "/srv".to_owned())
    );
}

#[test]
fn recent_matches_come_before_found_ones() {
    let recent = [
        PathBuf::from("/h/old plan.txt"),
        PathBuf::from("/h/notes.txt"),
    ];
    let found = [
        PathBuf::from("/h/x/planets.odt"),
        PathBuf::from("/h/old plan.txt"),
        PathBuf::from("/h/y/my plan.txt"),
    ];
    assert_eq!(
        rank_files("plan", &recent, &found),
        [
            PathBuf::from("/h/old plan.txt"),
            PathBuf::from("/h/x/planets.odt"),
            PathBuf::from("/h/y/my plan.txt"),
        ]
    );
    // No query: the recent files, as they are.
    assert_eq!(rank_files("", &recent, &found), recent);
}

// -------------------------------------------------------------- groups

fn apps() -> Vec<Candidate> {
    let mut v: Vec<Candidate> = (0..20)
        .map(|i| cand(&format!("tool{i:02}.desktop"), &format!("Tool {i:02}")))
        .collect();
    v.push(cand("org.pikkoos.TestApp.desktop", "TestApp"));
    v
}

#[test]
fn all_mode_groups_are_capped_at_eight() {
    let apps = apps();
    let uses = HashMap::new();
    let home = PathBuf::from("/home/u");
    let files: Vec<PathBuf> = (0..12)
        .map(|i| home.join(format!("Documents/tool notes {i}.txt")))
        .collect();
    let groups = all_groups(&Sources {
        query: "tool",
        apps: &apps,
        uses: &uses,
        pinned: &[],
        files: &files,
        home: &home,
        answer: None,
    });
    let kinds: Vec<ResultKind> = groups.iter().map(|(k, _)| *k).collect();
    assert_eq!(kinds, [ResultKind::Apps, ResultKind::Files]);
    for (_, items) in &groups {
        assert_eq!(items.len(), MAX_PER_GROUP);
    }
    assert_eq!(MAX_PER_GROUP, 8);
}

/// Task 29: Log out, Restart and Shut down are commands too; each goes
/// through the same flow as the menu bar's (apps asked to close first).
#[test]
fn log_out_restart_and_shut_down_are_commands() {
    let apps = apps();
    let uses = HashMap::new();
    let home = PathBuf::from("/home/u");
    for (query, want) in [
        ("shut down", Command::ShutDown),
        ("power off", Command::ShutDown),
        ("restart", Command::Restart),
        ("reboot", Command::Restart),
        ("log out", Command::LogOut),
        ("sign out", Command::LogOut),
    ] {
        let groups = all_groups(&Sources {
            query,
            apps: &apps,
            uses: &uses,
            pinned: &[],
            files: &[],
            home: &home,
            answer: None,
        });
        let commands = groups
            .iter()
            .find(|(k, _)| *k == ResultKind::Commands)
            .unwrap_or_else(|| panic!("no Commands for {query}"));
        assert_eq!(commands.1[0].target, Target::Command(want), "{query}");
    }
    assert_eq!(Command::ShutDown.name(), "Shut down");
    assert_eq!(Command::Restart.name(), "Restart");
    assert_eq!(Command::LogOut.name(), "Log out");
    for c in [Command::ShutDown, Command::Restart, Command::LogOut] {
        assert!(c.detail().ends_with("(asks first)"), "{c:?}");
    }
}

#[test]
fn test_lists_testapp_and_commands_and_answers_are_their_own_groups() {
    let apps = apps();
    let uses = HashMap::new();
    let home = PathBuf::from("/home/u");
    let pinned = ["firefox.desktop".to_owned()];
    let groups = all_groups(&Sources {
        query: "Test",
        apps: &apps,
        uses: &uses,
        pinned: &pinned,
        files: &[],
        home: &home,
        answer: None,
    });
    assert_eq!(groups.len(), 1);
    let (kind, items) = &groups[0];
    assert_eq!(*kind, ResultKind::Apps);
    assert_eq!(items[0].title, "TestApp");
    assert_eq!(
        items[0].target,
        Target::App("org.pikkoos.TestApp.desktop".into())
    );
    assert!(items[0].pinnable, "not pinned yet");

    let groups = all_groups(&Sources {
        query: "lock",
        apps: &apps,
        uses: &uses,
        pinned: &[],
        files: &[],
        home: &home,
        answer: None,
    });
    let commands = groups
        .iter()
        .find(|(k, _)| *k == ResultKind::Commands)
        .expect("Commands");
    assert_eq!(commands.1[0].target, Target::Command(Command::Lock));

    let groups = all_groups(&Sources {
        query: "wifi",
        apps: &apps,
        uses: &uses,
        pinned: &[],
        files: &[],
        home: &home,
        answer: None,
    });
    let settings = groups
        .iter()
        .find(|(k, _)| *k == ResultKind::Settings)
        .expect("Settings");
    assert_eq!(settings.1[0].target, Target::Setting(Setting::WiFi));

    let groups = all_groups(&Sources {
        query: "2+3*4",
        apps: &apps,
        uses: &uses,
        pinned: &[],
        files: &[],
        home: &home,
        answer: Some("14".into()),
    });
    assert_eq!(groups[0].0, ResultKind::Calculator);
    assert_eq!(groups[0].1[0].target, Target::Answer("14".into()));
}

// -------------------------------------------------------------- tokens

fn listed(target: Target, open_with: &[&str], pinnable: bool) -> Listed {
    Listed {
        title: "x".into(),
        detail: String::new(),
        target,
        open_with: open_with
            .iter()
            .map(|id| OpenWithApp {
                desktop_id: (*id).into(),
                name: "App".into(),
            })
            .collect(),
        pinnable,
    }
}

#[test]
fn open_rejects_unknown_token() {
    let mut tokens = ResultTokens::default();
    let file = PathBuf::from("/home/u/notes.txt");
    let first = tokens.issue(
        Surface::CommandBar,
        vec![
            (
                ResultKind::Apps,
                vec![listed(Target::App("a.desktop".into()), &[], true)],
            ),
            (
                ResultKind::Files,
                vec![listed(Target::File(file.clone()), &["edit.desktop"], false)],
            ),
        ],
    );
    let app = first[0].items[0].token.clone();
    let doc = first[1].items[0].token.clone();
    assert_ne!(app, doc);
    assert!(app.len() >= 16, "unguessable: {app}");
    assert_eq!(
        tokens.resolve(Surface::CommandBar, &app),
        Some(&Target::App("a.desktop".into()))
    );
    // Unknown, or from another surface.
    assert_eq!(tokens.resolve(Surface::CommandBar, "nope"), None);
    assert_eq!(tokens.resolve(Surface::Dock, &app), None);
    assert_eq!(
        tokens.act(Surface::CommandBar, "nope", &ResultAction::Open),
        Err(STALE_RESULTS)
    );
    // The result's own actions, and only those.
    assert_eq!(
        tokens.act(Surface::CommandBar, &doc, &ResultAction::CopyPath),
        Ok(Act::CopyPath(file.clone()))
    );
    assert_eq!(
        tokens.act(
            Surface::CommandBar,
            &doc,
            &ResultAction::OpenWith {
                desktop_id: "edit.desktop".into()
            }
        ),
        Ok(Act::OpenWith(file.clone(), "edit.desktop".into()))
    );
    assert_eq!(
        tokens.act(
            Surface::CommandBar,
            &doc,
            &ResultAction::OpenWith {
                desktop_id: "evil.desktop".into()
            }
        ),
        Err(NOT_OFFERED)
    );
    assert_eq!(
        tokens.act(Surface::CommandBar, &doc, &ResultAction::PinToDock),
        Err(NOT_OFFERED)
    );
    assert_eq!(
        tokens.act(Surface::CommandBar, &app, &ResultAction::CopyPath),
        Err(NOT_OFFERED)
    );
    assert_eq!(
        tokens.act(Surface::CommandBar, &app, &ResultAction::PinToDock),
        Ok(Act::Pin("a.desktop".into()))
    );
    assert_eq!(
        tokens.act(Surface::CommandBar, &app, &ResultAction::Open),
        Ok(Act::Open(Target::App("a.desktop".into())))
    );
    // New results: the old tokens stop working.
    let second = tokens.issue(
        Surface::CommandBar,
        vec![(
            ResultKind::Commands,
            vec![listed(Target::Command(Command::Lock), &[], false)],
        )],
    );
    assert_eq!(tokens.resolve(Surface::CommandBar, &app), None);
    assert_eq!(tokens.resolve(Surface::CommandBar, &doc), None);
    let lock = &second[0].items[0];
    assert_eq!(
        tokens.resolve(Surface::CommandBar, &lock.token),
        Some(&Target::Command(Command::Lock))
    );
    assert!(!lock.copyable && !lock.pinnable && lock.open_with.is_empty());
    // Empty groups aren't sent; a group is cut to eight.
    let many: Vec<Listed> = (0..12)
        .map(|i| listed(Target::App(format!("{i}.desktop")), &[], false))
        .collect();
    let third = tokens.issue(
        Surface::CommandBar,
        vec![(ResultKind::Apps, many), (ResultKind::Files, vec![])],
    );
    assert_eq!(third.len(), 1);
    assert_eq!(third[0].items.len(), 8);
}

#[test]
fn present_on_each_other_screen_and_stop_presenting() {
    let screens = vec![
        ("DP-1".to_owned(), "DELL U2720Q".to_owned()),
        ("HDMI-A-1".to_owned(), "Projector".to_owned()),
    ];
    let found = present_commands("present", &screens, false);
    let titles: Vec<&str> = found.iter().map(|l| l.title.as_str()).collect();
    assert_eq!(titles, ["Present on DELL U2720Q", "Present on Projector"]);
    assert_eq!(found[0].target, Target::Present(Some("DP-1".into())));
    assert!(found.iter().all(|l| !l.pinnable && l.open_with.is_empty()));
    // By the screen's name too, and by what people call it.
    let found = present_commands("projector", &screens, false);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].target, Target::Present(Some("HDMI-A-1".into())));
    assert_eq!(present_commands("slides", &screens, false).len(), 2);
    // While presenting: only "Stop presenting".
    let found = present_commands("present", &screens, true);
    let titles: Vec<&str> = found.iter().map(|l| l.title.as_str()).collect();
    assert_eq!(titles, ["Stop presenting"]);
    assert_eq!(found[0].target, Target::Present(None));
    // Nothing typed, nothing that matches, or one screen only: nothing.
    assert!(present_commands("", &screens, false).is_empty());
    assert!(present_commands("zebra", &screens, false).is_empty());
    assert!(present_commands("present", &[], false).is_empty());
}
