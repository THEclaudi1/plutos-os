//! Pikko-packages-only rollback for converted and ext4 machines (no snapshots there). It installs
//! every installed Pikko package at one older version from the apt pool (which keeps the previous
//! two releases), then holds those packages for 7 days so unattended-upgrades does not undo the
//! rollback. Ubuntu's own packages are never touched: the plan is simulated first and refused if
//! apt would install, upgrade or remove anything that is not a Pikko package.
use crate::backend::{Ctx, SnapError, run_ok};
use pikko_os_core::Runner;
use std::path::PathBuf;

type Result<T> = std::result::Result<T, SnapError>;

/// What Settings shows when `Safety` is `PikkoPackagesOnly`.
pub const WORDS_PIKKO_ONLY: &str = "Updates on this computer can go back for Plutos's own parts only. Ubuntu's parts update as usual.";

/// How long the rollback holds the packages.
pub const HOLD_SECS: u64 = 7 * 86_400;

/// Records the held names and when the hold ends, so it can be lifted later.
const HOLD_FILE: &str = "snapup/pikko-only-hold";

pub fn hold_file(ctx: &Ctx) -> PathBuf {
    ctx.var.join(HOLD_FILE)
}

/// A Debian version: only the characters dpkg allows, and never an option or a path.
pub fn valid_version(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 100
        && v.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-' | '~' | ':'))
}

/// Installed Pikko package names from `dpkg-query -W -f='${Package} ${db:Status-Abbrev}\n'`:
/// names starting `pikko` whose status is installed (`ii`), sorted, no repeats.
pub fn pikko_packages(dpkg_query_out: &str) -> Vec<String> {
    let mut v: Vec<String> = dpkg_query_out
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let name = it.next()?;
            let status = it.next()?;
            (name.starts_with("pikko") && status.starts_with('i')).then(|| name.to_string())
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

/// `name=version` for each package.
pub fn pinned(names: &[String], version: &str) -> Vec<String> {
    names.iter().map(|n| format!("{n}={version}")).collect()
}

/// The package names apt would change in a simulated run (`Inst`, `Remv`, `Purg` lines).
pub fn changed_by(simulation: &str) -> Vec<String> {
    simulation
        .lines()
        .filter(|l| l.starts_with("Inst ") || l.starts_with("Remv ") || l.starts_with("Purg "))
        .filter_map(|l| l.split_whitespace().nth(1).map(str::to_string))
        .collect()
}

/// Names in `changed` that are not Pikko's own.
pub fn foreign(changed: &[String]) -> Vec<String> {
    changed
        .iter()
        .filter(|n| !n.starts_with("pikko"))
        .cloned()
        .collect()
}

fn argv<'a>(head: &[&'a str], tail: &'a [String]) -> Vec<&'a str> {
    head.iter()
        .copied()
        .chain(tail.iter().map(String::as_str))
        .collect()
}

/// Roll every installed Pikko package back to `version`. Nothing changes unless the whole set
/// can be installed at that version and touches no Ubuntu package.
pub fn rollback_pikko(ctx: &Ctx, r: &dyn Runner, version: &str) -> Result<Vec<String>> {
    if !valid_version(version) {
        return Err(SnapError(format!("{version:?} is not a version")));
    }
    let listing = run_ok(
        r,
        &["dpkg-query", "-W", "-f=${Package} ${db:Status-Abbrev}\\n"],
    )?;
    let names = pikko_packages(&listing);
    if names.is_empty() {
        return Err(SnapError("no Plutos packages are installed".into()));
    }
    let pins = pinned(&names, version);
    // Lift any earlier hold first: apt will not move a held package.
    release(ctx, r)?;
    let sim = run_ok(
        r,
        &argv(
            &["apt-get", "-s", "-y", "--allow-downgrades", "install"],
            &pins,
        ),
    )?;
    let bad = foreign(&changed_by(&sim));
    if !bad.is_empty() {
        return Err(SnapError(format!(
            "going back would change parts that are not Plutos's ({}), so nothing was changed",
            bad.join(", ")
        )));
    }
    run_ok(
        r,
        &argv(&["apt-get", "-y", "--allow-downgrades", "install"], &pins),
    )?;
    run_ok(r, &argv(&["apt-mark", "hold"], &names))?;
    let until = ctx.now + HOLD_SECS;
    let path = hold_file(ctx);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, format!("{until}\n{}\n", names.join("\n")))?;
    std::fs::rename(tmp, path)?;
    Ok(names)
}

/// Lift the hold now (used before a new rollback and when it has expired).
pub fn release(ctx: &Ctx, r: &dyn Runner) -> Result<()> {
    let path = hold_file(ctx);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(());
    };
    let names: Vec<String> = text
        .lines()
        .skip(1)
        .filter(|n| n.starts_with("pikko"))
        .map(str::to_string)
        .collect();
    if !names.is_empty() {
        run_ok(r, &argv(&["apt-mark", "unhold"], &names))?;
    }
    std::fs::remove_file(path)?;
    Ok(())
}

/// Lift the hold when its 7 days are over. Returns true when it did.
pub fn release_if_expired(ctx: &Ctx, r: &dyn Runner) -> Result<bool> {
    let Ok(text) = std::fs::read_to_string(hold_file(ctx)) else {
        return Ok(false);
    };
    let until: u64 = text
        .lines()
        .next()
        .and_then(|l| l.trim().parse().ok())
        .unwrap_or(0);
    if ctx.now < until {
        return Ok(false);
    }
    release(ctx, r)?;
    Ok(true)
}
