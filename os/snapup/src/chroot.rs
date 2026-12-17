//! Running the update inside the snapshot (Spike C's CHROOT_BINDS). Every mount happens in a
//! private mount namespace (`unshare --mount --propagation private`), so the mounts vanish with
//! the process even if it is killed, and nothing mounted for the update is ever visible to the
//! running system.
use crate::backend::{Ctx, SnapError, run_ok};
use pikko_os_core::Runner;
use std::path::Path;

/// A `policy-rc.d` that forbids every service action, bound over an (empty) file in the snapshot
/// for the duration of the update only; `update` creates that file and removes it afterwards.
pub const POLICY_RC_D_REL: &str = "usr/sbin/policy-rc.d";
const POLICY_RC_D: &str = "#!/bin/sh\n# pikko-snapup: no service is started or stopped from inside a snapshot update\nexit 101\n";

/// Files inside a root that write the shared `/boot/grub` or the ESP. They are replaced by a
/// logging no-op for the whole update; the second lock is the empty staging `/boot` (Ubuntu's kernel
/// hook runs `update-grub` only when `/boot/grub/grub.cfg` exists, which the staging copy lacks).
pub const BLOCKED: [&str; 3] = [
    "usr/sbin/update-grub",
    "usr/sbin/update-grub2",
    "usr/sbin/grub-install",
];

/// What the no-op prints into the blocked log; the tests look for it.
pub const BLOCKED_LOG: &str = "/run/pikko-snapup-blocked.log";

const BLOCKED_SCRIPT: &str = "#!/bin/sh\n# pikko-snapup: never touch the shared /boot/grub or the ESP from inside a snapshot update\necho \"SNAPUP-BLOCKED $0 $*\" >> /run/pikko-snapup-blocked.log\nexit 0\n";

/// Starts the inner step of the update in a private mount namespace. The inner step is this same
/// binary (`__inner <id>`); it inherits the `PIKKO_*` overrides through the environment.
pub fn update(ctx: &Ctx, r: &dyn Runner, id: &str) -> Result<(), SnapError> {
    let exe = ctx.self_exe.to_string_lossy().into_owned();
    // The mount point for policy-rc.d; an existing real file is bound over and left alone.
    let policy = ctx.snapshot(id).join(POLICY_RC_D_REL);
    let made_policy = !policy.exists() && policy.parent().is_some_and(Path::is_dir);
    if made_policy {
        std::fs::write(&policy, b"")?;
    }
    let res = run_ok(
        r,
        &[
            "unshare",
            "--mount",
            "--propagation",
            "private",
            "env",
            "PIKKO_SNAPUP_INNER=1",
            &exe,
            "__inner",
            id,
        ],
    )
    .map(|_| ());
    if made_policy {
        let _ = std::fs::remove_file(&policy);
    }
    res
}

/// Inside the namespace: bind `/dev /proc /sys /run`, a staging `/boot`, the blocked no-ops, then
/// `unattended-upgrade` in the snapshot. The origin rules are the snapshot's own
/// `52pikko-auto-updates` drop-in and Ubuntu's, so they match an ext4 machine exactly: no origin is
/// passed on the command line.
pub fn inner(ctx: &Ctx, r: &dyn Runner, id: &str) -> Result<(), SnapError> {
    let snap = ctx.snapshot(id);
    let stage = ctx.stage(id);
    let (snap_s, stage_s) = (
        snap.to_string_lossy().into_owned(),
        stage.to_string_lossy().into_owned(),
    );
    let blocked = ctx.var.join("snapup").join("blocked-grub");
    std::fs::create_dir_all(blocked.parent().unwrap())?;
    std::fs::write(&blocked, BLOCKED_SCRIPT)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o755))?;
    }
    let blocked_s = blocked.to_string_lossy().into_owned();

    run_ok(r, &["mount", "--rbind", "/dev", &format!("{snap_s}/dev")])?;
    run_ok(
        r,
        &["mount", "-t", "proc", "proc", &format!("{snap_s}/proc")],
    )?;
    run_ok(
        r,
        &["mount", "-t", "sysfs", "sysfs", &format!("{snap_s}/sys")],
    )?;
    // A fresh /run, not the live one: /run/systemd holds the sockets a package script could use to
    // restart or stop services of the running system. Only two things are let through: the
    // resolver's folder (resolv.conf is a link into /run/systemd/resolve, so DNS works) read-only,
    // and the blocked-tools log, which the tests read from the live /run.
    run_ok(
        r,
        &[
            "mount",
            "-t",
            "tmpfs",
            "-o",
            "mode=755",
            "tmpfs",
            &format!("{snap_s}/run"),
        ],
    )?;
    std::fs::create_dir_all(snap.join("run/lock"))?;
    std::fs::create_dir_all(snap.join("run/systemd/resolve"))?;
    if Path::new("/run/systemd/resolve").is_dir() {
        let res = format!("{snap_s}/run/systemd/resolve");
        run_ok(r, &["mount", "--bind", "/run/systemd/resolve", &res])?;
        run_ok(r, &["mount", "-o", "remount,bind,ro", &res])?;
    }
    // The live side of the log is `<ctx.run>/…`; inside the snapshot it is always /run/….
    let log_rel = BLOCKED_LOG.trim_start_matches("/run/");
    let log_live = ctx.run.join(log_rel);
    if !log_live.exists() {
        std::fs::write(&log_live, b"")?;
    }
    let log_in = snap.join(BLOCKED_LOG.trim_start_matches('/'));
    std::fs::write(&log_in, b"")?;
    run_ok(
        r,
        &[
            "mount",
            "--bind",
            &log_live.to_string_lossy(),
            &log_in.to_string_lossy(),
        ],
    )?;
    run_ok(r, &["mount", "--bind", &stage_s, &format!("{snap_s}/boot")])?;
    // No package script may start, stop or restart a service while the update runs: the root is
    // not the one running. policy-rc.d answering 101 tells invoke-rc.d "not allowed".
    let policy = ctx.var.join("snapup").join("policy-rc.d");
    std::fs::write(&policy, POLICY_RC_D)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&policy, std::fs::Permissions::from_mode(0o755))?;
    }
    let policy_dst = snap.join(POLICY_RC_D_REL);
    if policy_dst.exists() {
        run_ok(
            r,
            &[
                "mount",
                "--bind",
                &policy.to_string_lossy(),
                &policy_dst.to_string_lossy(),
            ],
        )?;
    }
    for rel in BLOCKED {
        if snap.join(rel).exists() {
            run_ok(
                r,
                &["mount", "--bind", &blocked_s, &format!("{snap_s}/{rel}")],
            )?;
        }
    }
    // A failed list refresh is not fatal: unattended-upgrade then works from the lists the running
    // root already has, and fails by itself if there is nothing to read.
    let _ = r.run(&["chroot", &snap_s, "apt-get", "-q", "update"]);
    run_ok(
        r,
        &[
            "chroot",
            &snap_s,
            "env",
            "DEBIAN_FRONTEND=noninteractive",
            "unattended-upgrade",
            "-v",
        ],
    )
    .map(|_| ())
}
