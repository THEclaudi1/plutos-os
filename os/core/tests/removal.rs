use pikko_os_core::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const DAY: u64 = 86_400;
static N: AtomicUsize = AtomicUsize::new(0);

fn applied(unused_since: Option<u64>) -> Journal {
    let mut j = Journal::new(Profile::Converted, 1_000);
    j.state = JournalState::Applied;
    j.gnome_unused_since_unix = unused_since;
    j
}

#[test]
fn removal_not_offered_before_30_days() {
    let j = applied(Some(1_000_000));
    assert_eq!(removal_offer(&j, 1_000_000 + 30 * DAY - 1, 50_000), None);
    assert_eq!(removal_offer(&j, 1_000_000, 50_000), None);
    // Never started counting: nothing to offer.
    assert_eq!(removal_offer(&applied(None), 9_999_999_999, 50_000), None);
    // Only an applied conversion offers it.
    for state in [
        JournalState::Applying,
        JournalState::Undoing,
        JournalState::Undone,
        JournalState::GnomeRemoved,
    ] {
        let mut j = applied(Some(1_000_000));
        j.state = state;
        assert_eq!(removal_offer(&j, 1_000_000 + 90 * DAY, 50_000), None);
    }
}

#[test]
fn removal_offered_at_30_days() {
    let j = applied(Some(1_000_000));
    let o = removal_offer(&j, 1_000_000 + 30 * DAY, 50_000).expect("offered at 30 days");
    assert_eq!(o.size_mb, 1536);
    assert_eq!(o.words, "Remove the old Ubuntu desktop (frees ~1.5 GB)");
    assert!(removal_offer(&j, 1_000_000 + 400 * DAY, 50_000).is_some());
}

#[test]
fn removal_argv_is_apt_remove_of_the_listed_packages() {
    let a = removal_argv();
    assert_eq!(&a[..3], ["apt-get", "-y", "remove"]);
    let pkgs: Vec<&str> = a[3..].iter().map(String::as_str).collect();
    for p in [
        "gdm3",
        "gnome-shell",
        "ubuntu-session",
        "gnome-session-bin",
        "gnome-session-common",
    ] {
        assert!(pkgs.contains(&p), "{p} missing from {pkgs:?}");
    }
    // Never a Pikko package, the keyring, the user's apps or the shared schemas.
    for p in &pkgs {
        assert!(!p.starts_with("pikko-"), "{p}");
        assert!(!p.starts_with("libreoffice"), "{p}");
        assert!(
            ![
                "gnome-keyring",
                "firefox",
                "gsettings-desktop-schemas",
                "nautilus",
                "gnome-text-editor"
            ]
            .contains(p),
            "{p}"
        );
        assert!(!p.starts_with('-') && !p.contains('*'), "{p}");
    }
    let mut sorted = pkgs.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), pkgs.len(), "duplicates in gnome-remove.list");
}

#[test]
fn after_removal_the_state_is_gnome_removed_and_undo_is_refused() {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "pikko-removal-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("conversion.json");
    let mut j = applied(Some(5));
    j.steps.push(Entry {
        step: Step::BootTheme,
        status: StepStatus::Done,
    });
    mark_removed(&mut j);
    assert_eq!(j.state, JournalState::GnomeRemoved);
    j.save(&path).unwrap();

    let rec = Recorder::new();
    let ex = Executor {
        runner: &rec,
        target: Target::Host,
        journal_path: path.clone(),
        progress: &|_| {},
    };
    let e = ex.undo().expect_err("undo must be refused");
    assert_eq!(
        e.to_string(),
        "The old Ubuntu desktop was removed. To go back, install ubuntu-desktop-minimal first."
    );
    assert!(rec.calls().is_empty(), "nothing may run: {:?}", rec.calls());
    let after = Journal::load(&path).unwrap().unwrap();
    assert_eq!(after.state, JournalState::GnomeRemoved);
    assert_eq!(after.steps[0].status, StepStatus::Done);
    let _ = std::fs::remove_dir_all(&dir);
}
