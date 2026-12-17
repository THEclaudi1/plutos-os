use crate::exif::{read_exif, resolve_taken};
use crate::{Index, NewPhoto, thumb};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{SystemTime, UNIX_EPOCH};

const EXTENSIONS: [&str; 7] = ["jpg", "jpeg", "png", "webp", "gif", "heic", "heif"];
pub const DECODE_THREADS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScanProgress {
    pub done: u32,
    pub total: u32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScanReport {
    /// Files looked at this run (new or changed); unchanged files are not.
    pub examined: u64,
    pub indexed: u64,
    /// Corrupt, zero-byte, truncated, over-large or unreadable files: counted, never shown.
    pub skipped: u64,
    pub unchanged: u64,
    pub cancelled: bool,
}

struct Job {
    rel: String,
    path: PathBuf,
    mtime: i64,
    size: u64,
}

fn unix(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    }
}

fn is_jpeg(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))
}

/// A complete JPEG reaches its own EOI marker. Walks the segments and the entropy-coded data, so
/// bytes after EOI (motion-photo video, MPF trailers, padding) do not matter, while a cut-off file
/// ends before any EOI and is refused.
fn jpeg_complete(p: &Path) -> bool {
    use std::io::{BufReader, Read, Seek, SeekFrom};
    let Ok(f) = std::fs::File::open(p) else {
        return false;
    };
    let Ok(len) = f.metadata().map(|m| m.len()) else {
        return false;
    };
    let mut r = BufReader::new(f);
    fn rb(r: &mut impl Read) -> Option<u8> {
        let mut b = [0u8; 1];
        r.read_exact(&mut b).ok()?;
        Some(b[0])
    }
    if rb(&mut r) != Some(0xFF) || rb(&mut r) != Some(0xD8) {
        return false;
    }
    // `pending` is a marker already read while scanning entropy-coded data
    let mut pending: Option<u8> = None;
    loop {
        let m = match pending.take() {
            Some(m) => m,
            None => {
                let Some(mut b) = rb(&mut r) else {
                    return false;
                };
                if b != 0xFF {
                    return false;
                }
                while b == 0xFF {
                    let Some(n) = rb(&mut r) else { return false };
                    if n != 0xFF {
                        b = n;
                        break;
                    }
                }
                b
            }
        };
        match m {
            0xD9 => return true,
            0x01 | 0xD0..=0xD8 => continue, // no payload
            0x00 => return false,
            _ => {}
        }
        let (Some(hi), Some(lo)) = (rb(&mut r), rb(&mut r)) else {
            return false;
        };
        let seg = u16::from_be_bytes([hi, lo]) as i64;
        if seg < 2 {
            return false;
        }
        if r.seek(SeekFrom::Current(seg - 2)).is_err() {
            return false;
        }
        if r.stream_position().map_or(true, |pos| pos > len) {
            return false;
        }
        if m == 0xDA {
            // entropy-coded data: FF00 is a stuffed byte, FFD0-D7 restarts, anything else a marker
            loop {
                let Some(b) = rb(&mut r) else { return false };
                if b != 0xFF {
                    continue;
                }
                let mut n = rb(&mut r);
                while n == Some(0xFF) {
                    n = rb(&mut r);
                }
                match n {
                    None => return false,
                    Some(0x00) | Some(0xD0..=0xD7) => {}
                    Some(x) => {
                        pending = Some(x);
                        break;
                    }
                }
            }
        }
    }
}

fn process(job: &Job, now: i64) -> Option<NewPhoto> {
    if job.size == 0 {
        return None;
    }
    if is_jpeg(&job.path) && !jpeg_complete(&job.path) {
        return None; // cut off: some decoders fill the rest with grey instead of failing
    }
    // header first: a claimed size over the cap is refused before anything is allocated
    let (w, h) = thumb::dimensions(&job.path).ok()?;
    let img = thumb::decode(&job.path).ok()?;
    if img.width() != w || img.height() != h {
        return None;
    }
    let e = read_exif(&job.path);
    // libheif applies the file's irot/imir itself (and `dimensions` reports the turned size), so
    // the EXIF orientation of a HEIF file must not be applied a second time
    let orientation = if thumb::is_heif(&job.path) {
        1
    } else {
        e.orientation
    };
    Some(NewPhoto {
        rel_path: job.rel.clone(),
        mtime: job.mtime,
        size: job.size,
        taken_unix: Some(resolve_taken(e.taken_unix, job.mtime, now)),
        lat_lon: e.lat_lon,
        width: w,
        height: h,
        orientation,
    })
}

fn record(index: &Index, report: &mut ScanReport, job: &Job, r: Option<NewPhoto>) {
    report.examined += 1;
    match r {
        Some(p) => {
            index.upsert(&p);
            report.indexed += 1;
        }
        None => {
            // a changed file that no longer decodes must not stay listed
            index.remove(&job.rel);
            report.skipped += 1;
        }
    }
}

pub fn scan(
    root: &Path,
    index: &Index,
    cancel: &AtomicBool,
    progress: &dyn Fn(ScanProgress),
) -> ScanReport {
    scan_with_threads(root, index, cancel, progress, DECODE_THREADS)
}

/// `threads` is capped at 4. Reads only; the index lives elsewhere than `root`.
pub fn scan_with_threads(
    root: &Path,
    index: &Index,
    cancel: &AtomicBool,
    progress: &dyn Fn(ScanProgress),
    threads: usize,
) -> ScanReport {
    let threads = threads.clamp(1, DECODE_THREADS);
    let mut report = ScanReport::default();
    let mut jobs = Vec::new();
    for entry in walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if cancel.load(Ordering::SeqCst) {
            report.cancelled = true;
            return report;
        }
        if !entry.file_type().is_file() {
            continue; // directories, and symlinks (never followed)
        }
        let ext_ok = entry
            .path()
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()));
        if !ext_ok {
            continue;
        }
        let Ok(md) = entry.metadata() else {
            report.skipped += 1;
            continue;
        };
        let Ok(rel) = entry.path().strip_prefix(root) else {
            continue;
        };
        let Some(rel) = rel.to_str() else { continue };
        let mtime = md.modified().map(unix).unwrap_or(0);
        if index.stamp(rel) == Some((mtime, md.len())) {
            report.unchanged += 1;
            continue;
        }
        jobs.push(Job {
            rel: rel.to_string(),
            path: entry.path().to_path_buf(),
            mtime,
            size: md.len(),
        });
    }

    let now = unix(SystemTime::now());
    let total = jobs.len() as u32;
    if threads == 1 {
        // inline: cancellation is then exact, at most one file after the request
        for (n, job) in jobs.iter().enumerate() {
            if cancel.load(Ordering::SeqCst) {
                report.cancelled = true;
                break;
            }
            let r = std::panic::catch_unwind(|| process(job, now)).unwrap_or(None);
            record(index, &mut report, job, r);
            progress(ScanProgress {
                done: n as u32 + 1,
                total,
            });
        }
        return report;
    }
    let next = AtomicUsize::new(0);
    let (tx, rx) = mpsc::sync_channel::<(usize, Option<NewPhoto>)>(0);
    let mut done = 0u32;
    std::thread::scope(|s| {
        for _ in 0..threads {
            let tx = tx.clone();
            let (jobs, next) = (&jobs, &next);
            s.spawn(move || {
                loop {
                    // checked between files: at most one file per thread is in flight when cancelled
                    if cancel.load(Ordering::SeqCst) {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(job) = jobs.get(i) else { break };
                    // a panic inside a decoder must not take the scan down
                    let r = std::panic::catch_unwind(|| process(job, now)).unwrap_or(None);
                    if tx.send((i, r)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        for (i, r) in rx {
            record(index, &mut report, &jobs[i], r);
            done += 1;
            progress(ScanProgress { done, total });
        }
    });
    if cancel.load(Ordering::SeqCst) && (report.examined as usize) < jobs.len() {
        report.cancelled = true;
    }
    report
}
