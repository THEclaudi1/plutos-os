//! `pikko-export <in> <fmt> <out> [--replace] [--today YYYY-MM-DD]`
//!
//! Loads and validates a Pikko file, exports it, and writes `<out>` by writing a temporary file
//! next to it and then moving it into place. An existing `<out>` is never overwritten without
//! `--replace`, and the input file is never overwritten at all.

use pikko_export::{ExportOptions, Format, export};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str =
    "Usage: pikko-export <in> <docx|xlsx|pptx|pdf> <out> [--replace] [--today YYYY-MM-DD]";
/// The container's own unpacked cap is 64 MB; a file far past that is not read at all.
const MAX_INPUT_BYTES: u64 = 96 * 1024 * 1024;

fn fail(msg: &str) -> ExitCode {
    eprintln!("{msg}");
    ExitCode::from(1)
}

/// Days since 1970-01-01 for a civil date (proleptic Gregorian).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn parse_today(s: &str) -> Option<i32> {
    let mut it = s.split('-');
    let (y, m, d) = (it.next()?, it.next()?, it.next()?);
    if it.next().is_some() || y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return None;
    }
    let (y, m, d): (i64, i64, i64) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let dim = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + i64::from(leap),
        _ => return None,
    };
    if !(1..=dim).contains(&d) {
        return None;
    }
    i32::try_from(days_from_civil(y, m, d)).ok()
}

fn system_today() -> i32 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    (secs / 86_400) as i32
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// Write `bytes` to a temporary file beside `out`, then move it into place.
fn write_atomic(out: &Path, bytes: &[u8], replace: bool) -> Result<(), String> {
    let dir = match out.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let name = out
        .file_name()
        .ok_or("The output name is not a file name.")?
        .to_string_lossy()
        .into_owned();
    let tmp = dir.join(format!(".{name}.pikko-tmp-{}", std::process::id()));
    let cleanup = |e: String| {
        let _ = fs::remove_file(&tmp);
        e
    };
    {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| format!("Cannot write next to {}: {e}.", out.display()))?;
        f.write_all(bytes)
            .and_then(|_| f.sync_all())
            .map_err(|e| cleanup(format!("Cannot write the file: {e}.")))?;
    }
    if replace {
        if out.is_dir() {
            return Err(cleanup(format!("{} is a folder.", out.display())));
        }
        return fs::rename(&tmp, out)
            .map_err(|e| cleanup(format!("Cannot put the file in place: {e}.")));
    }
    let exists = || format!("{} already exists. Nothing was changed.", out.display());
    // A hard link fails when the name is taken, so there is no gap between check and create.
    match fs::hard_link(&tmp, out) {
        Ok(()) => {
            let _ = fs::remove_file(&tmp);
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(cleanup(exists())),
        Err(_) => {
            // Some file systems (USB sticks) have no hard links; check, then move.
            if fs::symlink_metadata(out).is_ok() {
                return Err(cleanup(exists()));
            }
            fs::rename(&tmp, out)
                .map_err(|e| cleanup(format!("Cannot put the file in place: {e}.")))
        }
    }
}

fn main() -> ExitCode {
    let mut pos: Vec<String> = Vec::new();
    let mut replace = false;
    let mut today: Option<i32> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--replace" => replace = true,
            "--today" => match args.next().as_deref().and_then(parse_today) {
                Some(d) => today = Some(d),
                None => {
                    eprintln!("--today needs a real date written like 2026-01-15.");
                    return ExitCode::from(2);
                }
            },
            s if s.starts_with("--") => {
                eprintln!("Unknown option {s}.\n{USAGE}");
                return ExitCode::from(2);
            }
            _ => pos.push(a),
        }
    }
    if pos.len() != 3 {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let Some(fmt) = Format::parse(&pos[1]) else {
        eprintln!("Unknown format {}. Use docx, xlsx, pptx or pdf.", pos[1]);
        return ExitCode::from(2);
    };
    let (input, out) = (Path::new(&pos[0]), Path::new(&pos[2]));
    if same_file(input, out) {
        return fail("The output is the file being exported. Choose another name.");
    }
    if !replace && fs::symlink_metadata(out).is_ok() {
        return fail(&format!(
            "{} already exists. Nothing was changed.",
            out.display()
        ));
    }
    match fs::metadata(input) {
        Ok(m) if m.len() > MAX_INPUT_BYTES => {
            return fail("This file is too big to export.");
        }
        Ok(_) => {}
        Err(e) => return fail(&format!("Cannot read {}: {e}.", input.display())),
    }
    let bytes = match fs::read(input) {
        Ok(b) => b,
        Err(e) => return fail(&format!("Cannot read {}: {e}.", input.display())),
    };
    let container = match pikko_doc::load(&bytes) {
        Ok(c) => c,
        Err(e) => return fail(&e.to_string()),
    };
    let opts = ExportOptions {
        today_days: today.unwrap_or_else(system_today),
    };
    let data = match export(&container, fmt, &opts) {
        Ok(d) => d,
        Err(e) => return fail(&e.to_string()),
    };
    match write_atomic(out, &data, replace) {
        Ok(()) => ExitCode::SUCCESS,
        Err(m) => fail(&m),
    }
}
