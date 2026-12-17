use crate::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct Photo {
    pub id: i64,
    pub rel_path: String,
    pub taken_unix: Option<i64>,
    pub lat_lon: Option<(f32, f32)>,
    pub width: u32,
    pub height: u32,
    pub orientation: u8,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewPhoto {
    pub rel_path: String,
    pub mtime: i64,
    pub size: u64,
    pub taken_unix: Option<i64>,
    pub lat_lon: Option<(f32, f32)>,
    pub width: u32,
    pub height: u32,
    pub orientation: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    NewestFirst,
    OldestFirst,
}

/// SQLite index of the photos found. It is only a cache: deleting the file costs a rescan.
pub struct Index {
    db: Connection,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS photos (
  id INTEGER PRIMARY KEY,
  rel_path TEXT NOT NULL UNIQUE,
  mtime INTEGER NOT NULL,
  size INTEGER NOT NULL,
  taken_unix INTEGER,
  lat REAL, lon REAL,
  width INTEGER NOT NULL, height INTEGER NOT NULL,
  orientation INTEGER NOT NULL DEFAULT 1
);
CREATE INDEX IF NOT EXISTS photos_taken ON photos (COALESCE(taken_unix, mtime), id);
PRAGMA user_version = 1;";

fn open_checked(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
    db.execute_batch(SCHEMA)?;
    Ok(db)
}

impl Index {
    pub fn open(path: &Path) -> Result<Index> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let db = match open_checked(path) {
            Ok(db) => db,
            Err(_) => {
                // damaged or from something else: a cache, so start over
                for ext in ["", "-wal", "-shm"] {
                    let mut p = path.as_os_str().to_owned();
                    p.push(ext);
                    let _ = std::fs::remove_file(p);
                }
                open_checked(path)?
            }
        };
        Ok(Index { db })
    }

    pub fn photos(&self, order: Order, offset: u32, limit: u32) -> Vec<Photo> {
        let dir = if order == Order::NewestFirst {
            "DESC"
        } else {
            "ASC"
        };
        let sql = format!(
            "SELECT id, rel_path, taken_unix, lat, lon, width, height, orientation, size FROM photos \
             ORDER BY COALESCE(taken_unix, mtime) {dir}, id {dir} LIMIT ?1 OFFSET ?2"
        );
        let Ok(mut st) = self.db.prepare(&sql) else {
            return vec![];
        };
        let rows = st.query_map(params![limit, offset], |r| {
            let lat: Option<f64> = r.get(3)?;
            let lon: Option<f64> = r.get(4)?;
            Ok(Photo {
                id: r.get(0)?,
                rel_path: r.get(1)?,
                taken_unix: r.get(2)?,
                lat_lon: lat.zip(lon).map(|(a, b)| (a as f32, b as f32)),
                width: r.get(5)?,
                height: r.get(6)?,
                orientation: r.get::<_, i64>(7)? as u8,
                size: r.get::<_, i64>(8)? as u64,
            })
        });
        match rows {
            Ok(it) => it.filter_map(|r| r.ok()).collect(),
            Err(_) => vec![],
        }
    }

    /// One photo by its id.
    pub fn get(&self, id: i64) -> Option<Photo> {
        self.db
            .query_row(
                "SELECT id, rel_path, taken_unix, lat, lon, width, height, orientation, size \
                 FROM photos WHERE id = ?1",
                params![id],
                |r| {
                    let lat: Option<f64> = r.get(3)?;
                    let lon: Option<f64> = r.get(4)?;
                    Ok(Photo {
                        id: r.get(0)?,
                        rel_path: r.get(1)?,
                        taken_unix: r.get(2)?,
                        lat_lon: lat.zip(lon).map(|(a, b)| (a as f32, b as f32)),
                        width: r.get(5)?,
                        height: r.get(6)?,
                        orientation: r.get::<_, i64>(7)? as u8,
                        size: r.get::<_, i64>(8)? as u64,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn count(&self) -> u64 {
        self.db
            .query_row("SELECT COUNT(*) FROM photos", [], |r| r.get::<_, i64>(0))
            .unwrap_or(0) as u64
    }

    pub fn upsert(&self, p: &NewPhoto) {
        let _ = self.db.execute(
            "INSERT INTO photos (rel_path, mtime, size, taken_unix, lat, lon, width, height, orientation) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9) \
             ON CONFLICT(rel_path) DO UPDATE SET mtime=?2, size=?3, taken_unix=?4, lat=?5, lon=?6, \
             width=?7, height=?8, orientation=?9",
            params![
                p.rel_path,
                p.mtime,
                p.size as i64,
                p.taken_unix,
                p.lat_lon.map(|l| l.0 as f64),
                p.lat_lon.map(|l| l.1 as f64),
                p.width,
                p.height,
                p.orientation
            ],
        );
    }

    /// Forget a path that is now known to be bad (so a changed file is retried, a dead one dropped).
    pub fn remove(&self, rel_path: &str) {
        let _ = self
            .db
            .execute("DELETE FROM photos WHERE rel_path = ?1", params![rel_path]);
    }

    /// (mtime, size) recorded for a path, for the incremental check.
    pub fn stamp(&self, rel_path: &str) -> Option<(i64, u64)> {
        self.db
            .query_row(
                "SELECT mtime, size FROM photos WHERE rel_path = ?1",
                params![rel_path],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)? as u64)),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Drop rows whose file is no longer under `root`.
    pub fn forget_missing(&self, root: &Path) {
        let paths: Vec<String> = match self.db.prepare("SELECT rel_path FROM photos") {
            Ok(mut st) => match st.query_map([], |r| r.get(0)) {
                Ok(it) => it.filter_map(|r| r.ok()).collect(),
                Err(_) => return,
            },
            Err(_) => return,
        };
        let _ = self.db.execute_batch("BEGIN");
        for rel in paths {
            if std::fs::symlink_metadata(root.join(&rel)).is_err() {
                self.remove(&rel);
            }
        }
        let _ = self.db.execute_batch("COMMIT");
    }
}
