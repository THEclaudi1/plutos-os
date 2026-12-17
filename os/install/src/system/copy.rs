//! `CopySystem`: `unsquashfs` into the target in chunks of whole files, with
//! progress in MB. A resume starts again at the last finished chunk from a
//! clean file list; the files of a half-written chunk are simply written again
//! (`unsquashfs -f`), so the tree always ends up the same as a clean copy.

use super::{check_target, fail, run_ok};
use crate::journal::InstallJournal;
use crate::secrets::SecretKind;
use crate::stages::{Ctx, Stage, StageError, StageId};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

pub struct CopySystem {
    /// The image on the stick (`filesystem.squashfs`).
    pub squashfs: PathBuf,
    /// The mounted target. Never `/`.
    pub target: PathBuf,
    /// Where the file lists go. Never inside the target.
    pub work: PathBuf,
    /// A chunk ends once it holds at least this many MB of file data.
    pub chunk_mb: u64,
}

impl CopySystem {
    pub fn new(squashfs: PathBuf, target: PathBuf) -> CopySystem {
        CopySystem {
            squashfs,
            target,
            work: PathBuf::from("/run/pikko-install/copy"),
            chunk_mb: 64,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Relative to the image root, no leading slash; "" is the root itself.
    pub path: String,
    pub is_dir: bool,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub size: u64,
}

fn token(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    if s.is_empty() {
        return None;
    }
    let end = s.find(char::is_whitespace).unwrap_or(s.len());
    Some((&s[..end], &s[end..]))
}

fn is_date(t: &str) -> bool {
    let b = t.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

fn mode_of(perms: &str) -> Option<u32> {
    let c: Vec<char> = perms.chars().collect();
    if c.len() < 10 {
        return None;
    }
    let mut m = 0u32;
    for (i, ch) in c[1..10].iter().enumerate() {
        let shift = 6 - 3 * (i / 3) as u32;
        let bit = match (i % 3, ch) {
            (0, 'r') => 4,
            (1, 'w') => 2,
            (2, 'x') => 1,
            (2, 's' | 't') => 1,
            _ => 0,
        };
        m |= bit << shift;
        match (i, ch) {
            (2, 's' | 'S') => m |= 0o4000,
            (5, 's' | 'S') => m |= 0o2000,
            (8, 't' | 'T') => m |= 0o1000,
            _ => {}
        }
    }
    Some(m)
}

/// Parse `unsquashfs -llnumeric`: `perms uid/gid size date time path[ -> target]`.
pub fn parse_listing(text: &str) -> Result<Vec<Entry>, StageError> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some((perms, rest)) = token(line) else {
            continue;
        };
        if !matches!(
            perms.chars().next(),
            Some('d' | '-' | 'l' | 'c' | 'b' | 'p' | 's')
        ) {
            continue;
        }
        let Some((owner, mut rest)) = token(rest) else {
            continue;
        };
        let Some((uid, gid)) = owner.split_once('/') else {
            continue;
        };
        let (Ok(uid), Ok(gid)) = (uid.parse::<u32>(), gid.parse::<u32>()) else {
            return Err(fail("the image listing has a name instead of a number"));
        };
        let mut size = None;
        loop {
            let Some((t, r)) = token(rest) else {
                break;
            };
            if is_date(t) {
                let Some((_time, r2)) = token(r) else { break };
                let path = r2.strip_prefix(' ').unwrap_or(r2);
                let path = path.split(" -> ").next().unwrap_or(path);
                let rel = match path.strip_prefix("squashfs-root") {
                    Some("") => "",
                    Some(p) if p.starts_with('/') => &p[1..],
                    _ => {
                        return Err(fail("the image listing has an unexpected path"));
                    }
                };
                out.push(Entry {
                    path: rel.to_string(),
                    is_dir: perms.starts_with('d'),
                    mode: mode_of(perms).ok_or_else(|| fail("odd permissions in listing"))?,
                    uid,
                    gid,
                    // Only regular files carry data (a link's size is its text, a
                    // device's is a number pair).
                    size: if perms.starts_with('-') {
                        size.unwrap_or(0)
                    } else {
                        0
                    },
                });
                break;
            }
            if size.is_none() {
                size = t.trim_end_matches(',').parse::<u64>().ok();
            }
            rest = r;
        }
    }
    Ok(out)
}

/// Whole files in image order, grouped so each group holds at least
/// `chunk_mb` MB of data (the last may hold less). Returns, per group, the
/// file names and the cumulative MB (rounded up) when the group is done.
pub fn plan_chunks(entries: &[Entry], chunk_mb: u64) -> Vec<(Vec<String>, u64)> {
    let limit = chunk_mb.max(1) * 1024 * 1024;
    let mut out = Vec::new();
    let (mut cur, mut cur_bytes, mut total, mut last) = (Vec::new(), 0u64, 0u64, 0u64);
    // Units must grow with every part, or a resume could not tell parts apart.
    let mut unit = |total: u64| {
        last = total.div_ceil(1024 * 1024).max(last + 1);
        last
    };
    for e in entries.iter().filter(|e| !e.is_dir) {
        cur.push(e.path.clone());
        cur_bytes += e.size;
        total += e.size;
        if cur_bytes >= limit {
            out.push((std::mem::take(&mut cur), unit(total)));
            cur_bytes = 0;
        }
    }
    if !cur.is_empty() {
        out.push((cur, unit(total)));
    }
    out
}

impl Stage for CopySystem {
    fn id(&self) -> StageId {
        StageId::CopySystem
    }

    fn needs(&self, _: &InstallJournal) -> &'static [SecretKind] {
        &[]
    }

    fn run(&self, ctx: &mut Ctx, resume_from: u64) -> Result<(), StageError> {
        check_target(&self.target)?;
        if self.work.starts_with(&self.target) {
            return Err(fail("the copy's work folder must not be inside the target"));
        }
        let sq = self.squashfs.to_string_lossy().into_owned();
        let target = self.target.to_string_lossy().into_owned();
        if !self.target.is_dir() {
            return Err(fail("the target folder is not there"));
        }
        let o = run_ok(ctx.runner, &["unsquashfs", "-llnumeric", &sq], None)?;
        let entries = parse_listing(&String::from_utf8_lossy(&o.stdout))?;
        if entries.is_empty() {
            return Err(fail("the system image lists no files"));
        }
        // Folders first, with their modes and owners; safe to repeat.
        for e in entries.iter().filter(|e| e.is_dir) {
            let p = if e.path.is_empty() {
                self.target.clone()
            } else {
                self.target.join(&e.path)
            };
            std::fs::create_dir_all(&p)
                .map_err(|x| fail(format!("cannot make folder {}: {x}", e.path)))?;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(e.mode))
                .map_err(|x| fail(format!("cannot set folder mode {}: {x}", e.path)))?;
            std::os::unix::fs::chown(&p, Some(e.uid), Some(e.gid))
                .map_err(|x| fail(format!("cannot set folder owner {}: {x}", e.path)))?;
        }
        std::fs::create_dir_all(&self.work).map_err(|x| fail(format!("no work folder: {x}")))?;
        let chunks = plan_chunks(&entries, self.chunk_mb);
        ctx.log(format!("copy: {} parts", chunks.len()));
        for (i, (names, done_mb)) in chunks.iter().enumerate() {
            if *done_mb <= resume_from {
                continue;
            }
            let list = self.work.join(format!("part-{i}.list"));
            std::fs::write(&list, names.join("\n") + "\n")
                .map_err(|x| fail(format!("cannot write the file list: {x}")))?;
            let l = list.to_string_lossy().into_owned();
            run_ok(
                ctx.runner,
                &[
                    "unsquashfs",
                    "-no-progress",
                    "-force",
                    "-no-wildcards",
                    "-dest",
                    &target,
                    "-extract-file",
                    &l,
                    &sq,
                ],
                None,
            )?;
            let _ = std::fs::remove_file(&list);
            ctx.report(*done_mb)?;
        }
        Ok(())
    }

    fn safe_point(&self) -> bool {
        // The image is on the stick.
        false
    }
}
