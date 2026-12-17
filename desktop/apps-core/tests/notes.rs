use pikko_apps_core::drafts::Draft;
use pikko_apps_core::notes::*;
use tempfile::tempdir;
use uuid::Uuid;

fn draft(id: Uuid, text: &str) -> Draft {
    Draft {
        app: "notes".into(),
        doc: id.to_string(),
        saved_at: 500,
        text: text.into(),
        pid: 1,
        pid_start: 1,
    }
}

fn note(body: &str, created: i64, updated: i64) -> Note {
    Note {
        id: Uuid::new_v4(),
        created,
        updated,
        pinned: false,
        body: body.into(),
    }
}

#[test]
fn new_note_exists_on_disk_at_once() {
    let d = tempdir().unwrap();
    let s = NotesStore::open(d.path()).unwrap();
    let n = s.new_note(100).unwrap();
    assert!(d.path().join(format!("{}.json", n.id)).exists());
    assert_eq!(n.body, "");
    assert_eq!((n.created, n.updated), (100, 100));
    assert_eq!(s.get(n.id).unwrap(), n);
}

#[test]
fn purge_empty_removes_only_untouched_new_notes() {
    let d = tempdir().unwrap();
    let s = NotesStore::open(d.path()).unwrap();
    let untouched = s.new_note(100).unwrap();
    let typed = note("hello", 100, 100);
    s.save(&typed).unwrap();
    let cleared = note("", 100, 200);
    s.save(&cleared).unwrap();
    assert_eq!(s.purge_empty(), 1);
    assert!(s.get(untouched.id).is_err());
    assert!(s.get(typed.id).is_ok());
    assert!(s.get(cleared.id).is_ok());
}

#[test]
fn recover_recreates_a_missing_note() {
    let d = tempdir().unwrap();
    let s = NotesStore::open(d.path()).unwrap();
    let id = Uuid::new_v4();
    let n = s.recover(&draft(id, "typed")).unwrap();
    assert_eq!(n.id, id);
    assert_eq!(s.get(id).unwrap().body, "typed");
    assert!(!d.path().join(format!("{id}.prev")).exists());
}

#[test]
fn pending_recoveries_skips_draft_equal_to_committed_body() {
    let d = tempdir().unwrap();
    let s = NotesStore::open(d.path()).unwrap();
    let n = note("same", 1, 2);
    s.save(&n).unwrap();
    assert!(pending_recoveries(&s, vec![draft(n.id, "same")]).is_empty());
    assert!(pending_recoveries(&s, vec![draft(n.id, "   \n")]).is_empty());
    assert_eq!(
        pending_recoveries(&s, vec![draft(n.id, "different")]).len(),
        1
    );
}

#[test]
fn pending_recoveries_counts_new_note_typed_before_first_commit() {
    let d = tempdir().unwrap();
    let s = NotesStore::open(d.path()).unwrap();
    let n = s.new_note(10).unwrap();
    let got = pending_recoveries(&s, vec![draft(n.id, "typed")]);
    assert_eq!(got.len(), 1);
    // Missing file, not deleted: counted. Missing file that is in deleted/: not counted.
    let gone = Uuid::new_v4();
    assert_eq!(pending_recoveries(&s, vec![draft(gone, "x")]).len(), 1);
    let del = note("old", 1, 2);
    s.save(&del).unwrap();
    s.delete(del.id).unwrap();
    assert!(pending_recoveries(&s, vec![draft(del.id, "x")]).is_empty());
    // Other apps' drafts and bad doc names are ignored.
    let mut other = draft(gone, "x");
    other.app = "files".into();
    assert!(pending_recoveries(&s, vec![other]).is_empty());
    let mut bad = draft(gone, "x");
    bad.doc = "../evil".into();
    assert!(pending_recoveries(&s, vec![bad]).is_empty());
}

#[test]
fn save_then_get_round_trips() {
    let d = tempdir().unwrap();
    let s = NotesStore::open(d.path()).unwrap();
    let mut n = note("Tamil: வணக்கம்\nline2", 5, 6);
    n.pinned = true;
    s.save(&n).unwrap();
    assert_eq!(s.get(n.id).unwrap(), n);
}

#[test]
fn save_is_atomic_no_temp_files_left() {
    let d = tempdir().unwrap();
    let s = NotesStore::open(d.path()).unwrap();
    let mut n = note("a", 1, 1);
    for i in 0..5 {
        n.body = format!("v{i}");
        s.save(&n).unwrap();
    }
    let names: Vec<String> = std::fs::read_dir(d.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n != "deleted")
        .collect();
    assert_eq!(names, vec![format!("{}.json", n.id)]);
}

#[test]
fn too_big_body_refused() {
    let d = tempdir().unwrap();
    let s = NotesStore::open(d.path()).unwrap();
    let ok = note(&"a".repeat(MAX_BODY_BYTES), 1, 1);
    s.save(&ok).unwrap();
    let big = Note {
        body: "a".repeat(MAX_BODY_BYTES + 1),
        ..ok.clone()
    };
    assert!(matches!(s.save(&big), Err(NotesError::TooBig)));
    assert_eq!(s.get(ok.id).unwrap().body.len(), MAX_BODY_BYTES);
}

#[test]
fn checklist_parse_and_toggle() {
    let body = "- [ ] milk\n- [x] eggs";
    let items = checklist_items(body);
    assert_eq!(
        items,
        vec![
            ChecklistItem {
                line: 0,
                done: false,
                text: "milk".into()
            },
            ChecklistItem {
                line: 1,
                done: true,
                text: "eggs".into()
            },
        ]
    );
    assert_eq!(toggle_item(body, 0), "- [x] milk\n- [x] eggs");
    assert_eq!(toggle_item(body, 1), "- [ ] milk\n- [ ] eggs");
    assert_eq!(toggle_item(body, 9), body);
    assert_eq!(toggle_item("plain\n- [ ] a\n", 0), "plain\n- [ ] a\n");
}

#[test]
fn title_trims_and_cuts_at_80() {
    assert_eq!(title_of("\n  \n   Hello  \nrest"), "Hello");
    assert_eq!(title_of(""), "");
    assert_eq!(title_of(&"é".repeat(100)).chars().count(), 80);
}

#[test]
fn pinned_sorts_first() {
    let d = tempdir().unwrap();
    let s = NotesStore::open(d.path()).unwrap();
    let a = note("old", 1, 10);
    let b = note("new", 1, 30);
    let mut c = note("pinned old", 1, 5);
    c.pinned = true;
    for n in [&a, &b, &c] {
        s.save(n).unwrap();
    }
    let ids: Vec<Uuid> = s.list().unwrap().into_iter().map(|m| m.id).collect();
    assert_eq!(ids, vec![c.id, b.id, a.id]);
}

#[test]
fn delete_restore_and_purge_after_30_days() {
    let d = tempdir().unwrap();
    let s = NotesStore::open(d.path()).unwrap();
    let n = note("bye", 1, 2);
    s.save(&n).unwrap();
    s.delete(n.id).unwrap();
    assert!(s.get(n.id).is_err());
    assert!(s.list().unwrap().is_empty());
    assert!(
        d.path()
            .join("deleted")
            .join(format!("{}.json", n.id))
            .exists()
    );
    s.restore(n.id).unwrap();
    assert_eq!(s.get(n.id).unwrap(), n);

    s.delete(n.id).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let day = 86_400;
    assert_eq!(s.purge_deleted(now + 29 * day), 0);
    assert_eq!(s.purge_deleted(now + 31 * day), 1);
    assert!(s.restore(n.id).is_err());
}

#[test]
fn recover_keeps_previous_body_in_prev() {
    let d = tempdir().unwrap();
    let s = NotesStore::open(d.path()).unwrap();
    let n = note("first", 1, 2);
    s.save(&n).unwrap();
    let r = s.recover(&draft(n.id, "second")).unwrap();
    assert_eq!(r.body, "second");
    assert_eq!(s.get(n.id).unwrap().body, "second");
    let prev = d.path().join(format!("{}.prev", n.id));
    assert_eq!(std::fs::read_to_string(&prev).unwrap(), "first");
    s.recover(&draft(n.id, "third")).unwrap();
    assert_eq!(std::fs::read_to_string(&prev).unwrap(), "second");
}

#[test]
fn backup_is_the_body_before_a_recovery() {
    use pikko_apps_core::drafts::Draft;
    use pikko_apps_core::notes::{Note, NotesStore};
    let dir = tempfile::tempdir().unwrap();
    let s = NotesStore::open(dir.path()).unwrap();
    let n = Note {
        id: uuid::Uuid::new_v4(),
        created: 10,
        updated: 10,
        pinned: false,
        body: "old text".into(),
    };
    s.save(&n).unwrap();
    assert_eq!(s.backup(n.id), None);
    s.recover(&Draft {
        app: "notes".into(),
        doc: n.id.to_string(),
        saved_at: 20,
        text: "new text".into(),
        pid: 1,
        pid_start: 1,
    })
    .unwrap();
    assert_eq!(s.backup(n.id).as_deref(), Some("old text"));
}
