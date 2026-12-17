//! The file the alarms and timers are kept in: `clock.json`, in a folder only the person can
//! open. A new one is written beside it and renamed into place, so a crash or a full disk never
//! leaves half a file. One that can't be used is set aside, never deleted.

use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use pikko_apps_core::clock::Now;
use pikko_apps_core::clock::keeper::Book;

const FILE: &str = "clock.json";
/// As many alarms and timers as fit, with the longest names, are under 100 KB.
const MAX_BYTES: u64 = 1024 * 1024;

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn at(dir: PathBuf) -> Store {
        Store { dir }
    }

    /// The alarms and timers as they were left. When the file can't be used it is set aside and
    /// the book says so to the person ([`Book::note_lost`]).
    pub fn load(&self, now: &Now) -> Book {
        let file = self.dir.join(FILE);
        match read(&file) {
            Ok(Some(book)) => book,
            Ok(None) => Book::default(),
            Err(why) => {
                let aside = self
                    .dir
                    .join(format!("{FILE}.broken-{}", now.wall.timestamp()));
                match fs::rename(&file, &aside) {
                    Ok(()) => eprintln!("pikko-ringer: {why}; kept as {}", aside.display()),
                    Err(e) => eprintln!("pikko-ringer: {why}; can't be set aside: {e}"),
                }
                let mut book = Book::default();
                book.note_lost(now.wall);
                book
            }
        }
    }

    pub fn save(&self, book: &Book) -> io::Result<()> {
        write_private(&self.dir, FILE, &serde_json::to_vec(book)?)
    }
}

/// `None` when there is no file yet.
fn read(file: &Path) -> Result<Option<Book>, String> {
    let open = match File::open(file) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("the alarms can't be read: {e}")),
    };
    let mut text = Vec::new();
    open.take(MAX_BYTES + 1)
        .read_to_end(&mut text)
        .map_err(|e| format!("the alarms can't be read: {e}"))?;
    if text.len() as u64 > MAX_BYTES {
        return Err("the alarms' file is far too big".to_owned());
    }
    let book: Book =
        serde_json::from_slice(&text).map_err(|e| format!("the alarms' file is broken: {e}"))?;
    if book.is_sound() {
        Ok(Some(book))
    } else {
        Err("the alarms' file isn't one of ours".to_owned())
    }
}

/// Writes `name` in `dir`, for the person only, in one step: what was there stays until the new
/// one is safely on the disk.
pub(crate) fn write_private(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    fs::set_permissions(dir, Permissions::from_mode(0o700))?;
    let new = dir.join(format!("{name}.new"));
    let written = (|| {
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&new)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&new, dir.join(name))?;
        File::open(dir)?.sync_all()
    })();
    if written.is_err() {
        // On a full disk this gives back what little it took.
        let _ = fs::remove_file(&new);
    }
    written
}

/// Reads a small file of the person's own: only an ordinary file, and at most `most` bytes, so a
/// pipe or a huge file in its place can't stop the ringer.
pub(crate) fn read_private(file: &Path, most: u64) -> io::Result<Vec<u8>> {
    if !fs::symlink_metadata(file)?.is_file() {
        return Err(io::Error::other("not an ordinary file"));
    }
    let mut text = Vec::new();
    File::open(file)?.take(most + 1).read_to_end(&mut text)?;
    if text.len() as u64 > most {
        return Err(io::Error::other("far too big"));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use pikko_apps_core::clock::keeper::{AlarmEdit, Keeper, Why};
    use pikko_apps_core::clock::{Days, MAX_ALARMS, MAX_TIMERS};
    use uuid::Uuid;

    fn now() -> Now {
        Now {
            wall: Utc.with_ymd_and_hms(2026, 12, 17, 12, 0, 0).unwrap(),
            boot: Uuid::from_u128(1),
            up_ms: 60_000,
        }
    }

    /// As much as fits, with names as long as they may be.
    fn full_book() -> Book {
        let mut k = Keeper::new(Book::default());
        let name = "ழ".repeat(60);
        for i in 0..MAX_ALARMS {
            let edit = AlarmEdit {
                id: None,
                hour: (i % 24) as u8,
                minute: (i % 60) as u8,
                days: Days::EVERY,
                date: None,
                name: name.clone(),
                on: true,
            };
            k.set_alarm(edit, &now(), &Utc).expect("an alarm");
        }
        for _ in 0..MAX_TIMERS {
            k.start_timer(600, &name, &now()).expect("a timer");
        }
        k.book().clone()
    }

    fn mode(p: &Path) -> u32 {
        fs::metadata(p).expect("there").permissions().mode() & 0o777
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut all: Vec<String> = fs::read_dir(dir)
            .expect("a folder")
            .map(|e| {
                e.expect("an entry")
                    .file_name()
                    .into_string()
                    .expect("a name")
            })
            .collect();
        all.sort();
        all
    }

    #[test]
    fn what_was_saved_reads_back() {
        let tmp = tempfile::tempdir().expect("a folder");
        let store = Store::at(tmp.path().join("pikko/clock"));
        assert_eq!(store.load(&now()), Book::default(), "nothing yet");
        let book = full_book();
        store.save(&book).expect("saved");
        assert_eq!(store.load(&now()), book);
        // Again, over the one that is there.
        store.save(&Book::default()).expect("saved");
        assert_eq!(store.load(&now()), Book::default());
        assert_eq!(names(&tmp.path().join("pikko/clock")), ["clock.json"]);
    }

    #[test]
    fn only_the_person_can_read_it() {
        let tmp = tempfile::tempdir().expect("a folder");
        let dir = tmp.path().join("pikko/clock");
        // A folder someone made too open is closed.
        fs::create_dir_all(&dir).expect("made");
        fs::set_permissions(&dir, Permissions::from_mode(0o755)).expect("set");
        let store = Store::at(dir.clone());
        store.save(&Book::default()).expect("saved");
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join("clock.json")), 0o600);
    }

    #[test]
    fn half_a_new_file_changes_nothing() {
        let tmp = tempfile::tempdir().expect("a folder");
        let store = Store::at(tmp.path().to_owned());
        let book = full_book();
        store.save(&book).expect("saved");
        // What a computer that lost power while writing leaves behind.
        fs::write(tmp.path().join("clock.json.new"), b"{\"version\":1,\"al").expect("written");
        assert_eq!(store.load(&now()), book);
        store.save(&book).expect("saved over it");
        assert_eq!(names(tmp.path()), ["clock.json"]);
    }

    #[test]
    fn a_file_it_cant_use_is_set_aside_and_said() {
        let good = serde_json::to_value(full_book()).expect("JSON");
        let with = |change: fn(&mut serde_json::Value)| {
            let mut v = good.clone();
            change(&mut v);
            serde_json::to_vec(&v).expect("JSON")
        };
        let too_many = with(|v| {
            let mut one = v["alarms"][0].clone();
            one["id"] = 500.into();
            v["next_id"] = 501.into();
            v["alarms"].as_array_mut().expect("a list").push(one);
        });
        for (what, text) in [
            ("empty", Vec::new()),
            ("cut off", b"{\"version\":1,\"next_id\":3,\"al".to_vec()),
            ("not JSON", b"\0\x01\x02".to_vec()),
            ("from a newer Plutos", with(|v| v["version"] = 2.into())),
            (
                "with a field it doesn't know",
                with(|v| v["extra"] = 1.into()),
            ),
            ("with 101 alarms", too_many),
            ("of 2 MB", vec![b' '; 2 * 1024 * 1024]),
        ] {
            let tmp = tempfile::tempdir().expect("a folder");
            fs::write(tmp.path().join("clock.json"), &text).expect("written");
            let store = Store::at(tmp.path().to_owned());
            let book = store.load(&now());
            assert!(book.alarms.is_empty() && book.timers.is_empty(), "{what}");
            assert_eq!(book.missed.len(), 1, "{what}");
            assert_eq!(book.missed[0].why, Why::Lost, "{what}");
            let kept = tmp.path().join("clock.json.broken-1797508800");
            assert_eq!(fs::read(kept).expect("kept"), text, "{what}");
            // The next one starts clean, and the old one stays.
            store.save(&book).expect("saved");
            assert_eq!(store.load(&now()), book, "{what}");
            assert_eq!(names(tmp.path()).len(), 2, "{what}");
        }
    }

    #[test]
    fn a_folder_that_cant_be_made_is_an_error() {
        let tmp = tempfile::tempdir().expect("a folder");
        // A file stands where the folder would be. (Tests run as root in the rig, so taking away
        // the right to write would not do.)
        fs::write(tmp.path().join("pikko"), b"").expect("written");
        let store = Store::at(tmp.path().join("pikko/clock"));
        assert!(store.save(&Book::default()).is_err());
        assert_eq!(
            store.load(&now()).missed[0].why,
            Why::Lost,
            "and it doesn't pretend that there are no alarms"
        );
    }
}
