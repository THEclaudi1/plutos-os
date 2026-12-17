//! Test helper: writes a draft, announces it, then sleeps before its commit.
//! Usage: draft_writer <state_dir> <notes_dir> <note_id> <text>
use pikko_apps_core::drafts::{DraftStore, current_pid_start};
use pikko_apps_core::notes::NotesStore;
use std::io::Write;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() != 5 {
        eprintln!("usage: draft_writer <state_dir> <notes_dir> <note_id> <text>");
        std::process::exit(2);
    }
    let drafts = DraftStore::new(
        a[1].as_ref(),
        "notes",
        std::process::id(),
        current_pid_start(),
    );
    drafts.write(&a[3], &a[4], 1000).unwrap();
    println!("DRAFT_WRITTEN");
    std::io::stdout().flush().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(60));
    // The commit that the test never lets happen.
    let store = NotesStore::open(a[2].as_ref()).unwrap();
    let id = a[3].parse().unwrap();
    let mut n = store.get(id).unwrap();
    n.body = a[4].clone();
    store.save(&n).unwrap();
}
