//! The module behind the Photos app. It owns the index of `~/Pictures`, the background scan,
//! the thumbnails, the viewer image and the edits, and answers in plain JSON. It holds no GTK
//! and no network code: nothing here sends a photo anywhere, and the original files are only
//! ever read (a saved edit is a new file beside the original).
//!
//! The page never sees a path. It names photos by index id, and every id is resolved to a file
//! under the Pictures root again before it is read or moved to the Bin.
#![allow(
    clippy::collapsible_if,
    clippy::needless_range_loop,
    clippy::type_complexity
)]

use pikko_photos_core::edits::{EditStack, preview, save_copy, view_jpeg};
use pikko_photos_core::{
    GroupBy, Index, Order, Photo, Place, PlaceIndex, ScanProgress, groups, month_group,
    place_title, scan_with_threads, thumbnail,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Instant, SystemTime};

/// The most photos one `list` answers with.
pub const MAX_PAGE: u32 = 200;
/// The long edge of a thumbnail, in pixels.
pub const THUMB_EDGE: u32 = 256;
/// The long edge of the viewer image, in pixels.
pub const VIEW_EDGE: u32 = 2400;
/// The long edge of an edit preview, in pixels.
pub const PREVIEW_EDGE: u32 = 1200;

const GONE: &str = "That photo isn't in the library any more.";
const NO_LIBRARY: &str = "The photo library couldn't be opened.";
/// Scan decode threads: gentle, so the window stays quick.
const SCAN_THREADS: usize = 2;

#[derive(Debug, Default, Clone, Copy)]
struct ScanState {
    running: bool,
    done: u32,
    total: u32,
    cancelled: bool,
}

#[derive(Default)]
struct Cache {
    views: Vec<(i64, Arc<Vec<u8>>)>,
    preview: Option<(i64, Arc<Vec<u8>>)>,
    /// Photos of the last group asked for: (key, index count, when, photos).
    members: Option<(String, u64, Instant, Arc<Vec<Photo>>)>,
}

struct Inner {
    root: PathBuf,
    db_path: PathBuf,
    thumbs_dir: PathBuf,
    places: Option<PlaceIndex>,
    reader: Mutex<Index>,
    scan: Mutex<ScanState>,
    cancel: AtomicBool,
    cache: Mutex<Cache>,
    buckets: Mutex<HashMap<(i32, i32), Option<Place>>>,
    warm: Mutex<Option<Sender<(PathBuf, PathBuf)>>>,
}

pub struct PhotosModule {
    inner: Arc<Inner>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The current thread (and the threads it starts) at a low priority.
fn lower_priority() {
    #[cfg(target_os = "linux")]
    // SAFETY: setpriority takes plain integers; who 0 is the calling thread on Linux.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
    }
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Whether `thumb` exists and is at least as new as `src`.
fn thumb_fresh(src: &Path, thumb: &Path) -> bool {
    match (mtime(src), mtime(thumb)) {
        (Some(s), Some(t)) => t >= s,
        (None, Some(_)) => true,
        _ => false,
    }
}

fn make_thumb(src: &Path, thumb: &Path) -> bool {
    if thumb_fresh(src, thumb) {
        return true;
    }
    let src = src.to_path_buf();
    let thumb = thumb.to_path_buf();
    // a decoder panic must not take the app down
    std::panic::catch_unwind(move || thumbnail(&src, THUMB_EDGE, &thumb).is_ok()).unwrap_or(false)
}

fn name_of(rel: &str) -> String {
    Path::new(rel)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The photo's shown size: the index keeps the stored size and the orientation.
fn shown_size(p: &Photo) -> (u32, u32) {
    if (5..=8).contains(&p.orientation) {
        (p.height, p.width)
    } else {
        (p.width, p.height)
    }
}

fn edit_words(e: impl std::fmt::Display) -> String {
    let t = e.to_string();
    if t.contains("must be") || t.contains("crop") {
        format!("Those edits can't be used: {t}.")
    } else {
        "That photo couldn't be edited.".to_owned()
    }
}

impl PhotosModule {
    /// `root` is `~/Pictures`; `data_dir` holds the index; `thumbs_dir` the thumbnail cache;
    /// `places_file` is the offline places file (a missing one only turns the places off).
    pub fn new(
        root: PathBuf,
        data_dir: &Path,
        thumbs_dir: PathBuf,
        places_file: &Path,
    ) -> Result<Arc<PhotosModule>, String> {
        let db_path = data_dir.join("index.sqlite");
        let reader = Index::open(&db_path).map_err(|_| NO_LIBRARY.to_owned())?;
        let places = PlaceIndex::load(places_file).ok();
        Ok(Arc::new(PhotosModule {
            inner: Arc::new(Inner {
                root,
                db_path,
                thumbs_dir,
                places,
                reader: Mutex::new(reader),
                scan: Mutex::new(ScanState::default()),
                cancel: AtomicBool::new(false),
                cache: Mutex::new(Cache::default()),
                buckets: Mutex::new(HashMap::new()),
                warm: Mutex::new(None),
            }),
        }))
    }

    // ---- the scan --------------------------------------------------------------------------

    /// Starts looking through the Pictures folder in a background thread at low priority. Does
    /// nothing when a look-through is already running. What an earlier run (or an earlier
    /// start of the app) indexed stays: only new and changed files are looked at.
    pub fn start_scan(&self) {
        {
            let mut st = lock(&self.inner.scan);
            if st.running {
                return;
            }
            *st = ScanState {
                running: true,
                ..ScanState::default()
            };
        }
        self.inner.cancel.store(false, Ordering::SeqCst);
        let me = self.inner.clone();
        let spawned = std::thread::Builder::new()
            .name("pikko-photos-scan".into())
            .spawn({
                let me = me.clone();
                move || {
                    lower_priority();
                    let cancelled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let Ok(index) = Index::open(&me.db_path) else {
                            return false;
                        };
                        let report = scan_with_threads(
                            &me.root,
                            &index,
                            &me.cancel,
                            &|p: ScanProgress| {
                                let mut st = lock(&me.scan);
                                st.done = p.done;
                                st.total = p.total;
                            },
                            SCAN_THREADS,
                        );
                        if !report.cancelled {
                            index.forget_missing(&me.root);
                        }
                        report.cancelled
                    }))
                    .unwrap_or(false);
                    let mut st = lock(&me.scan);
                    st.running = false;
                    st.cancelled = cancelled;
                }
            });
        if spawned.is_err() {
            lock(&me.scan).running = false;
        }
    }

    /// Asks the running look-through to stop. What it found stays in the library.
    pub fn cancel_scan(&self) {
        self.inner.cancel.store(true, Ordering::SeqCst);
    }

    pub fn scan_status(&self) -> Value {
        let st = *lock(&self.inner.scan);
        json!({ "running": st.running, "done": st.done, "total": st.total, "cancelled": st.cancelled })
    }

    // ---- the library -----------------------------------------------------------------------

    fn place_of(&self, p: &Photo) -> Option<Place> {
        let places = self.inner.places.as_ref()?;
        let (lat, lon) = p.lat_lon?;
        // ~1 km buckets, so a burst of photos costs one lookup
        let bucket = ((lat * 100.0).round() as i32, (lon * 100.0).round() as i32);
        lock(&self.inner.buckets)
            .entry(bucket)
            .or_insert_with(|| places.nearest(lat, lon))
            .clone()
    }

    /// Groups of the library. A place group holds only photos with GPS near a known city.
    pub fn groups(&self, by: GroupBy) -> Result<Value, String> {
        let index = Index::open(&self.inner.db_path).map_err(|_| NO_LIBRARY.to_owned())?;
        let places_on = self.inner.places.is_some();
        let list = match (by, &self.inner.places) {
            (GroupBy::Place, None) => vec![],
            (_, Some(p)) => groups(&index, p, by),
            (_, None) => groups(&index, &PlaceIndex::empty(), by),
        };
        let prefix = if by == GroupBy::Place {
            "place"
        } else {
            "month"
        };
        let rows: Vec<Value> = list
            .into_iter()
            .map(|g| {
                json!({
                    "key": format!("{prefix}:{}", g.title),
                    "title": g.title,
                    "count": g.count,
                    "cover": g.cover,
                    "cover_thumb": thumb_url(g.cover),
                })
            })
            .collect();
        Ok(json!({
            "by": prefix,
            "places_available": places_on,
            "total": index.count(),
            "groups": rows,
            "scan": self.scan_status(),
        }))
    }

    /// The photos of one group (all of them when the key is `all`), newest first.
    fn members(&self, key: &str) -> Result<Arc<Vec<Photo>>, String> {
        let index = Index::open(&self.inner.db_path).map_err(|_| NO_LIBRARY.to_owned())?;
        let count = index.count();
        {
            let c = lock(&self.inner.cache);
            if let Some((k, n, at, v)) = &c.members
                && k == key
                && *n == count
                && at.elapsed().as_secs() < 3
            {
                return Ok(v.clone());
            }
        }
        let (kind, title) = key.split_once(':').ok_or("That group isn't there.")?;
        let mut out = Vec::new();
        let mut offset = 0u32;
        loop {
            let page = index.photos(Order::NewestFirst, offset, 2000);
            if page.is_empty() {
                break;
            }
            offset += page.len() as u32;
            for p in page {
                let keep = match kind {
                    "month" => month_group(p.taken_unix).1 == title,
                    "place" => self
                        .place_of(&p)
                        .is_some_and(|pl| place_title(&pl) == title),
                    _ => false,
                };
                if keep {
                    out.push(p);
                }
            }
        }
        let out = Arc::new(out);
        lock(&self.inner.cache).members =
            Some((key.to_owned(), count, Instant::now(), out.clone()));
        Ok(out)
    }

    /// One page of a group: at most 200 photos. Thumbnails are made in the background for them.
    pub fn list(&self, group: &str, offset: u32, limit: u32) -> Result<Value, String> {
        let limit = limit.min(MAX_PAGE);
        let (photos, total) = if group == "all" {
            let r = lock(&self.inner.reader);
            (r.photos(Order::NewestFirst, offset, limit), r.count())
        } else {
            let all = self.members(group)?;
            let total = all.len() as u64;
            let page = all
                .iter()
                .skip(offset as usize)
                .take(limit as usize)
                .cloned()
                .collect();
            (page, total)
        };
        let mut warm = Vec::new();
        let items: Vec<Value> = photos
            .iter()
            .map(|p| {
                let (w, h) = shown_size(p);
                warm.push((self.inner.root.join(&p.rel_path), self.thumb_path(p)));
                json!({
                    "id": p.id,
                    "w": w,
                    "h": h,
                    "taken": p.taken_unix,
                    "name": name_of(&p.rel_path),
                    "thumb": thumb_url(p.id),
                })
            })
            .collect();
        self.warm(warm);
        Ok(json!({ "items": items, "total": total, "scan": self.scan_status() }))
    }

    // ---- thumbnails ------------------------------------------------------------------------

    fn thumb_path(&self, p: &Photo) -> PathBuf {
        self.inner
            .thumbs_dir
            .join(format!("{}-{}.jpg", p.id, p.size))
    }

    /// Hands paths to the one low-priority thread that makes thumbnails, so the grid does not
    /// wait for them on the window's thread.
    fn warm(&self, jobs: Vec<(PathBuf, PathBuf)>) {
        let jobs: Vec<_> = jobs
            .into_iter()
            .filter(|(s, t)| !thumb_fresh(s, t))
            .collect();
        if jobs.is_empty() {
            return;
        }
        let mut slot = lock(&self.inner.warm);
        if slot.is_none() {
            let (tx, rx) = channel::<(PathBuf, PathBuf)>();
            let started = std::thread::Builder::new()
                .name("pikko-photos-thumbs".into())
                .spawn(move || {
                    lower_priority();
                    for (src, thumb) in rx {
                        make_thumb(&src, &thumb);
                    }
                });
            if started.is_err() {
                return;
            }
            *slot = Some(tx);
        }
        if let Some(tx) = slot.as_ref() {
            for j in jobs {
                let _ = tx.send(j);
            }
        }
    }

    /// The thumbnail's JPEG bytes (made now when the background thread has not got to it).
    pub fn thumb_bytes(&self, id: i64) -> Option<Vec<u8>> {
        let p = lock(&self.inner.reader).get(id)?;
        let src = self.resolve(&p).ok()?;
        let thumb = self.thumb_path(&p);
        if make_thumb(&src, &thumb) {
            std::fs::read(thumb).ok()
        } else {
            None
        }
    }

    // ---- one photo -------------------------------------------------------------------------

    /// The photo's file, checked to be inside the Pictures folder (a changed index or a link
    /// can't point it elsewhere).
    fn resolve(&self, p: &Photo) -> Result<PathBuf, String> {
        let rel = Path::new(&p.rel_path);
        if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
            return Err(GONE.to_owned());
        }
        let full = self.inner.root.join(rel);
        let canon = full
            .canonicalize()
            .map_err(|_| "That photo is no longer there.".to_owned())?;
        let root = self
            .inner
            .root
            .canonicalize()
            .map_err(|_| GONE.to_owned())?;
        if !canon.starts_with(&root) {
            return Err(GONE.to_owned());
        }
        Ok(canon)
    }

    fn photo(&self, id: i64) -> Result<(Photo, PathBuf), String> {
        let p = lock(&self.inner.reader).get(id).ok_or(GONE)?;
        let path = self.resolve(&p)?;
        Ok((p, path))
    }

    /// The file a photo id names, for the host to move to the Bin.
    pub fn path_of(&self, id: i64) -> Result<PathBuf, String> {
        self.photo(id).map(|(_, p)| p)
    }

    /// The photo is in the Bin: drop it from the library and its thumbnail from the cache.
    pub fn forget(&self, id: i64) {
        let found = lock(&self.inner.reader).get(id);
        if let Some(p) = found {
            lock(&self.inner.reader).remove(&p.rel_path);
            let _ = std::fs::remove_file(self.thumb_path(&p));
        }
        let mut c = lock(&self.inner.cache);
        c.views.retain(|(i, _)| *i != id);
        c.members = None;
    }

    /// Opens a photo in the viewer: its facts, and the image the host serves at
    /// `pikko://app/photos/view/<id>`.
    pub fn open(&self, id: i64) -> Result<Value, String> {
        let (p, path) = self.photo(id)?;
        let bytes = Arc::new(
            std::panic::catch_unwind(|| view_jpeg(&path, VIEW_EDGE))
                .unwrap_or_else(|_| {
                    Err(pikko_photos_core::edits::EditError::Invalid(
                        "decoder".into(),
                    ))
                })
                .map_err(|_| "That photo couldn't be opened.".to_owned())?,
        );
        {
            let mut c = lock(&self.inner.cache);
            c.views.retain(|(i, _)| *i != id);
            c.views.push((id, bytes));
            while c.views.len() > 3 {
                c.views.remove(0);
            }
        }
        let (w, h) = shown_size(&p);
        let place = self.place_of(&p).map(|pl| place_title(&pl));
        Ok(json!({
            "id": id,
            "name": name_of(&p.rel_path),
            "w": w,
            "h": h,
            "taken": p.taken_unix,
            "place": place,
            "size": p.size,
            "view": format!("pikko://app/photos/view/{id}"),
        }))
    }

    /// The viewer image's bytes (made again when it has left the small cache).
    pub fn view_bytes(&self, id: i64) -> Option<Arc<Vec<u8>>> {
        if let Some((_, b)) = lock(&self.inner.cache).views.iter().find(|(i, _)| *i == id) {
            return Some(b.clone());
        }
        let (_, path) = self.photo(id).ok()?;
        view_jpeg(&path, VIEW_EDGE).ok().map(Arc::new)
    }

    /// Makes the edit preview (nothing is written to disk). `n` goes into the address so the
    /// page loads the new picture.
    pub fn edit_preview(&self, id: i64, e: &EditStack, n: u32) -> Result<Value, String> {
        e.validate().map_err(edit_words)?;
        let (_, path) = self.photo(id)?;
        let bytes = preview(&path, e, PREVIEW_EDGE).map_err(edit_words)?;
        lock(&self.inner.cache).preview = Some((id, Arc::new(bytes)));
        Ok(json!({ "preview": format!("pikko://app/photos/preview/{id}?n={n}") }))
    }

    pub fn preview_bytes(&self, id: i64) -> Option<Arc<Vec<u8>>> {
        match &lock(&self.inner.cache).preview {
            Some((i, b)) if *i == id => Some(b.clone()),
            _ => None,
        }
    }

    /// Saves the edits as a new copy beside the photo (the original is not touched, and an
    /// existing copy is never overwritten). The new copy joins the library at the next look.
    pub fn edit_save(&self, id: i64, e: &EditStack) -> Result<Value, String> {
        e.validate().map_err(edit_words)?;
        if e.is_identity() {
            return Err("There's nothing to save yet. Change something first.".to_owned());
        }
        let (_, path) = self.photo(id)?;
        let dir = path
            .parent()
            .ok_or("That photo has no folder.")?
            .to_path_buf();
        let out = save_copy(&path, e, &dir).map_err(|e| {
            if matches!(e, pikko_photos_core::edits::EditError::Io(_)) {
                "The copy couldn't be saved. There may not be room, or the folder is read-only."
                    .to_owned()
            } else {
                edit_words(e)
            }
        })?;
        self.start_scan();
        let name = out
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(json!({ "name": name }))
    }
}

fn thumb_url(id: i64) -> String {
    format!("pikko://app/photos/thumb/{id}")
}
