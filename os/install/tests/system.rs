//! Task 27: copy and configure stages against a scripted runner. The real
//! programs (unsquashfs, chroot, btrfs, snapper) run in
//! `os/docker/install-tests/t_configure.sh`.

use pikko_install::system::{
    FIRST_RUN_MARKER, SNAPUP_MARKER, create_account, parse_listing, plan_chunks, valid_login,
};
use pikko_install::*;
use std::cell::RefCell;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Output};
use std::rc::Rc;

const PW: &str = "test-password-Zq7!";

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pikko-system-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

type Answer = Box<dyn Fn(&[&str]) -> (i32, String)>;

struct Script {
    calls: RefCell<Vec<Vec<String>>>,
    stdins: RefCell<Vec<(Vec<String>, Vec<u8>)>>,
    answer: Answer,
}

#[derive(Clone)]
struct H(Rc<Script>);

fn script(answer: impl Fn(&[&str]) -> (i32, String) + 'static) -> H {
    H(Rc::new(Script {
        calls: RefCell::default(),
        stdins: RefCell::default(),
        answer: Box::new(answer),
    }))
}

impl H {
    fn out(&self, argv: &[&str]) -> Output {
        self.0
            .calls
            .borrow_mut()
            .push(argv.iter().map(|s| s.to_string()).collect());
        let (code, text) = (self.0.answer)(argv);
        Output {
            status: ExitStatus::from_raw(code << 8),
            stdout: text.into_bytes(),
            stderr: vec![],
        }
    }
    fn calls(&self) -> Vec<Vec<String>> {
        self.0.calls.borrow().clone()
    }
    fn called(&self, prog: &str) -> Vec<Vec<String>> {
        self.calls()
            .into_iter()
            .filter(|c| c.iter().any(|a| a == prog))
            .collect()
    }
}

impl pikko_os_core::Runner for H {
    fn run(&self, argv: &[&str]) -> io::Result<Output> {
        Ok(self.out(argv))
    }
    fn run_with_stdin(&self, argv: &[&str], stdin: &[u8]) -> io::Result<Output> {
        self.0
            .stdins
            .borrow_mut()
            .push((argv.iter().map(|s| s.to_string()).collect(), stdin.to_vec()));
        Ok(self.out(argv))
    }
}

fn answers() -> Answers {
    Answers {
        locale: "en_US.UTF-8".into(),
        keyboard: "us".into(),
        timezone: "Asia/Kolkata".into(),
        hostname: "pikko-laptop".into(),
        login: "asha".into(),
        full_name: "Asha Rao".into(),
        picture: None,
        encrypt: false,
        drivers: false,
        testing: false,
    }
}

fn journal() -> InstallJournal {
    InstallJournal::new(
        Mode::Advanced,
        OriginalFacts {
            disk_id: "d".into(),
            disk_size_mb: 1,
            ptable_dump: String::new(),
        },
        answers(),
        0,
    )
}

fn engine(stage: Box<dyn Stage>, h: &H, dir: &Path) -> Engine {
    Engine::new(
        vec![stage],
        Box::new(h.clone()),
        dir.join("EFI/pikko-install/journal.json"),
    )
}

// ---- the listing and the parts

const LISTING: &str = "\
drwxr-xr-x 0/0                  3 2025-05-01 12:00 squashfs-root
drwxr-xr-x 0/0                  3 2025-05-01 12:00 squashfs-root/etc
-rw------- 0/0           10485760 2025-05-01 12:00 squashfs-root/etc/big one
-rwsr-xr-x 0/0           10485760 2025-05-01 12:00 squashfs-root/etc/suid
lrwxrwxrwx 0/0                  3 2025-05-01 12:00 squashfs-root/etc/link -> big one
crw-rw-rw- 0/0              1,  3 2025-05-01 12:00 squashfs-root/etc/null
-rw-r--r-- 1000/1000         1000 2025-05-01 12:00 squashfs-root/etc/small
";

#[test]
fn listing_gives_modes_owners_sizes_and_names_with_spaces() {
    let es = parse_listing(LISTING).unwrap();
    assert_eq!(es.len(), 7);
    assert_eq!(es[0].path, "");
    assert!(es[0].is_dir);
    assert_eq!(es[2].path, "etc/big one");
    assert_eq!((es[2].mode, es[2].size), (0o600, 10485760));
    assert_eq!(es[3].mode, 0o4755);
    assert_eq!(es[4].path, "etc/link");
    assert!(!es[5].is_dir && es[5].size == 0);
    assert_eq!((es[6].uid, es[6].gid), (1000, 1000));
}

#[test]
fn parts_cover_every_file_once_and_units_strictly_grow() {
    let es = parse_listing(LISTING).unwrap();
    let parts = plan_chunks(&es, 8);
    let all: Vec<&String> = parts.iter().flat_map(|p| &p.0).collect();
    assert_eq!(all.len(), 5, "every non-folder exactly once");
    let units: Vec<u64> = parts.iter().map(|p| p.1).collect();
    assert!(units.windows(2).all(|w| w[0] < w[1]), "{units:?}");
    assert!(units[0] >= 1);
}

#[test]
fn copy_resume_starts_after_the_last_finished_part() {
    let dir = tmp("copy");
    let target = dir.join("target");
    std::fs::create_dir_all(&target).unwrap();
    // Folders in the listing belong to whoever owns the temporary folder, so the
    // test needs no root.
    let md = std::fs::metadata(&target).unwrap();
    let listing = LISTING
        .replace("0/0", &format!("{}/{}", md.uid(), md.gid()))
        .replace("1000/1000", &format!("{}/{}", md.uid(), md.gid()));
    let h = script(move |argv| {
        if argv.contains(&"-llnumeric") {
            (0, listing.clone())
        } else {
            (0, String::new())
        }
    });
    let mk = || {
        let mut c = CopySystem::new(PathBuf::from("/x/filesystem.squashfs"), target.clone());
        c.work = dir.join("work");
        c.chunk_mb = 8;
        Box::new(c) as Box<dyn Stage>
    };
    let parts = plan_chunks(&parse_listing(LISTING).unwrap(), 8);
    assert!(parts.len() >= 3);
    // Fresh run: one extraction per part.
    let mut j = journal();
    let mut e = engine(mk(), &h, &dir);
    e.secrets_mut().set(SecretKind::AccountPassword, PW.into());
    e.run(&mut j, &|_| {}).unwrap();
    assert_eq!(h.called("-extract-file").len(), parts.len());
    // Stopped after part 1: only the later parts run again.
    let listing2 = LISTING
        .replace("0/0", &format!("{}/{}", md.uid(), md.gid()))
        .replace("1000/1000", &format!("{}/{}", md.uid(), md.gid()));
    let h2 = script(move |argv| {
        (
            0,
            if argv.contains(&"-llnumeric") {
                listing2.clone()
            } else {
                String::new()
            },
        )
    });
    let mut j = journal();
    j.current = Some((StageId::CopySystem, parts[0].1));
    let mut e = engine(mk(), &h2, &dir);
    e.run(&mut j, &|_| {}).unwrap();
    assert_eq!(h2.called("-extract-file").len(), parts.len() - 1);
    // The file lists never go inside the target.
    assert!(
        std::fs::read_dir(&target)
            .unwrap()
            .all(|d| d.unwrap().file_name() != "part-0.list")
    );
}

#[test]
fn copy_never_targets_the_running_system() {
    let dir = tmp("copyroot");
    let h = script(|_| (0, String::new()));
    let mut c = CopySystem::new(PathBuf::from("/x/f.squashfs"), PathBuf::from("/"));
    c.work = dir.join("w");
    let mut j = journal();
    let mut e = engine(Box::new(c), &h, &dir);
    assert!(matches!(e.run(&mut j, &|_| {}), Err(StageError::Failed(_))));
    assert!(h.calls().is_empty(), "nothing was started");
}

// ---- configure

const R3_MOUNTS: &str = "\
/t /dev/loop0p5[/@] btrfs rw,noatime,subvolid=256,subvol=/@
/t/home /dev/loop0p5[/@home] btrfs rw,subvol=/@home
/t/var/log /dev/loop0p5[/@log] btrfs rw,subvol=/@log
/t/var/lib/flatpak /dev/loop0p5[/@flatpak] btrfs rw,subvol=/@flatpak
/t/.snapshots /dev/loop0p5[/@snapshots] btrfs rw,subvol=/@snapshots
/t/.pikko-roots /dev/loop0p5[/@roots] btrfs rw,subvol=/@roots
/t/var/lib/snapd /dev/loop0p5[/@snapd] btrfs rw,subvol=/@snapd
/t/var/snap /dev/loop0p5[/@varsnap] btrfs rw,subvol=/@varsnap
/t/boot /dev/loop0p4 ext4 rw,relatime
/t/boot/efi /dev/loop0p1 vfat rw,relatime
/t/dev udev devtmpfs rw
/t/proc proc proc rw
";

fn configure_runner(mounts: &'static str) -> H {
    script(move |argv| match argv[0] {
        "findmnt" => (0, mounts.to_string()),
        "blkid" => {
            let u = match *argv.last().unwrap() {
                "/dev/loop0p5" => "11111111-aaaa-bbbb-cccc-000000000005",
                "/dev/loop0p4" => "22222222-aaaa-bbbb-cccc-000000000004",
                "/dev/loop0p1" => "ABCD-1234",
                _ => "",
            };
            (0, format!("{u}\n"))
        }
        "chroot" if argv.get(2) == Some(&"getent") => (2, String::new()),
        _ => (0, String::new()),
    })
}

fn run_configure(
    h: &H,
    dir: &Path,
    j: &mut InstallJournal,
    pw: Option<&str>,
) -> Result<(), StageError> {
    let target = dir.join("t");
    let mut c = Configure::new(target);
    c.nm_source = dir.join("live-nm");
    let mut e = engine(Box::new(c), h, dir);
    if let Some(p) = pw {
        e.secrets_mut().set(SecretKind::AccountPassword, p.into());
    }
    let r = e.run(j, &|_| {});
    // A log line never has the password in it.
    assert!(e.log().iter().all(|l| !l.contains(PW)));
    r
}

fn rig(name: &str, mounts: &'static str) -> (PathBuf, H) {
    let dir = tmp(name);
    std::fs::create_dir_all(dir.join("t/etc")).unwrap();
    // The mount lines say /t; the scripted findmnt is given the real folder.
    let m: &'static str = Box::leak(
        mounts
            .replace("/t", dir.join("t").to_str().unwrap())
            .into_boxed_str(),
    );
    (dir, configure_runner(m))
}

#[test]
fn fstab_uses_uuids_and_r3_options() {
    let (dir, h) = rig("fstab", R3_MOUNTS);
    run_configure(&h, &dir, &mut journal(), Some(PW)).unwrap();
    let fstab = std::fs::read_to_string(dir.join("t/etc/fstab")).unwrap();
    let lines: Vec<&str> = fstab.lines().filter(|l| !l.starts_with('#')).collect();
    assert_eq!(lines.len(), 10, "{fstab}");
    assert!(lines.iter().all(|l| l.starts_with("UUID=")), "{fstab}");
    assert!(!fstab.contains("/dev/"), "{fstab}");
    assert!(lines[0].ends_with("/ btrfs defaults 0 0"), "{}", lines[0]);
    for (mp, sv) in [
        ("/home", "@home"),
        ("/var/log", "@log"),
        ("/var/lib/flatpak", "@flatpak"),
        ("/.snapshots", "@snapshots"),
        ("/.pikko-roots", "@roots"),
        ("/var/lib/snapd", "@snapd"),
        ("/var/snap", "@varsnap"),
    ] {
        assert!(
            lines
                .iter()
                .any(|l| l.contains(&format!(" {mp} btrfs subvol={sv} 0 0"))),
            "{mp}: {fstab}"
        );
    }
    assert!(fstab.contains(" /boot ext4 defaults 0 2"));
    assert!(fstab.contains("UUID=ABCD-1234 /boot/efi vfat umask=0077 0 1"));
    // /boot comes before /boot/efi
    assert!(fstab.find(" /boot ext4").unwrap() < fstab.find(" /boot/efi ").unwrap());
    assert!(!dir.join("t/etc/crypttab").exists());
    // R3: the full-snapshots marker is there.
    assert!(dir.join("t").join(SNAPUP_MARKER).exists());
    assert!(dir.join("t").join(FIRST_RUN_MARKER).exists());
}

#[test]
fn other_layouts_get_no_snapshot_marker() {
    let (dir, h) = rig(
        "ext4",
        "/t /dev/loop0p5 ext4 rw\n/t/boot/efi /dev/loop0p1 vfat rw\n",
    );
    run_configure(&h, &dir, &mut journal(), Some(PW)).unwrap();
    assert!(!dir.join("t").join(SNAPUP_MARKER).exists());
    assert!(dir.join("t").join(FIRST_RUN_MARKER).exists());
    assert!(h.called("snapper").is_empty(), "snapper is for btrfs roots");
}

#[test]
fn encrypted_root_gets_a_crypttab_by_uuid() {
    let (dir, _) = rig("luks", "");
    let m = format!(
        "{t} /dev/mapper/pikko-root[/@] btrfs rw,subvol=/@\n",
        t = dir.join("t").display()
    );
    let m: &'static str = Box::leak(m.into_boxed_str());
    let h = script(move |argv| match argv[0] {
        "findmnt" => (0, m.to_string()),
        "blkid" => (
            0,
            if argv.last() == Some(&"/dev/loop0p6") {
                "99999999-0000-0000-0000-000000000006\n"
            } else {
                "11111111-aaaa-bbbb-cccc-000000000005\n"
            }
            .to_string(),
        ),
        "cryptsetup" => (
            0,
            "/dev/mapper/pikko-root is active.\n  type:    LUKS2\n  device:  /dev/loop0p6\n".into(),
        ),
        "chroot" if argv.get(2) == Some(&"getent") => (2, String::new()),
        _ => (0, String::new()),
    });
    let mut j = journal();
    j.answers.encrypt = true;
    run_configure(&h, &dir, &mut j, Some(PW)).unwrap();
    let ct = std::fs::read_to_string(dir.join("t/etc/crypttab")).unwrap();
    assert_eq!(
        ct,
        "pikko-root UUID=99999999-0000-0000-0000-000000000006 none luks,discard\n"
    );
}

#[test]
fn network_connections_keep_mode_0600() {
    let (dir, h) = rig("nm", R3_MOUNTS);
    let live = dir.join("live-nm");
    std::fs::create_dir_all(&live).unwrap();
    std::fs::write(
        live.join("Home Wifi.nmconnection"),
        "[wifi-security]\npsk=SECRET-PSK-123\n",
    )
    .unwrap();
    std::fs::write(live.join("notes.txt"), "not a connection").unwrap();
    run_configure(&h, &dir, &mut journal(), Some(PW)).unwrap();
    let inst = h.called("install");
    assert_eq!(inst.len(), 1, "{inst:?}");
    let a = &inst[0];
    assert!(a.windows(2).any(|w| w[0] == "-m" && w[1] == "0600"));
    assert!(a.windows(2).any(|w| w[0] == "-o" && w[1] == "root"));
    assert!(a.last().unwrap().ends_with("Home Wifi.nmconnection"));
    // The Wi-Fi secret is never in anything we started or wrote.
    assert!(
        h.calls()
            .iter()
            .flatten()
            .all(|x| !x.contains("SECRET-PSK-123"))
    );
    assert!(
        h.0.stdins
            .borrow()
            .iter()
            .all(|(_, s)| !String::from_utf8_lossy(s).contains("SECRET-PSK-123"))
    );
}

const SNAPPER_TEMPLATE: &str = "# template\nSUBVOLUME=\"/\"\nFSTYPE=\"btrfs\"\n";

fn put_template(dir: &Path, body: &str) {
    let d = dir.join("t/usr/share/snapper/config-templates");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("default"), body).unwrap();
}

#[test]
fn snapper_config_is_written_by_hand_when_snapshots_is_mounted() {
    // R3: @snapshots is already at /.snapshots, so create-config (which makes that folder
    // itself) must not run; the spike's hand-written config is used.
    let (dir, h) = rig("snapper", R3_MOUNTS);
    put_template(&dir, SNAPPER_TEMPLATE);
    run_configure(&h, &dir, &mut journal(), Some(PW)).unwrap();
    assert!(h.called("snapper").is_empty(), "create-config must not run");
    let cfg = std::fs::read_to_string(dir.join("t/etc/snapper/configs/root")).unwrap();
    assert!(cfg.lines().any(|l| l == "SUBVOLUME=\"/\""), "{cfg}");
    let d = std::fs::read_to_string(dir.join("t/etc/default/snapper")).unwrap();
    assert!(d.lines().any(|l| l == "SNAPPER_CONFIGS=\"root\""), "{d}");
}

#[test]
fn snapper_create_config_is_only_the_fallback_without_a_template() {
    let (dir, h) = rig("snapper-fb", R3_MOUNTS);
    run_configure(&h, &dir, &mut journal(), Some(PW)).unwrap();
    let s = h.called("snapper");
    assert_eq!(s.len(), 1);
    assert_eq!(&s[0][0], "chroot");
    assert!(
        s[0].windows(3)
            .any(|w| w == ["-c", "root", "create-config"])
    );
    assert_eq!(s[0].last().unwrap(), "/");
    let calls = h.calls();
    let pos = |p: &str| calls.iter().position(|c| c.iter().any(|a| a == p)).unwrap();
    assert!(
        pos("snapper") < pos("update-initramfs"),
        "snapshot config before the initramfs"
    );
}

#[test]
fn password_reaches_chpasswd_only_on_stdin() {
    let (dir, h) = rig("pw", R3_MOUNTS);
    let mut j = journal();
    run_configure(&h, &dir, &mut j, Some(PW)).unwrap();
    assert!(h.calls().iter().flatten().all(|a| !a.contains(PW)), "argv");
    let st = h.0.stdins.borrow();
    let pws: Vec<_> = st
        .iter()
        .filter(|(a, _)| a.iter().any(|x| x == "chpasswd"))
        .collect();
    assert_eq!(pws.len(), 1);
    assert_eq!(pws[0].1, format!("asha:{PW}\n").into_bytes());
    assert_eq!(&pws[0].0[..2], ["chroot", dir.join("t").to_str().unwrap()]);
    // The only other stdin is the GRUB debconf answers, and it never holds the password; no
    // file under the folder has it either.
    for (argv, input) in st
        .iter()
        .filter(|(a, _)| !a.iter().any(|x| x == "chpasswd"))
    {
        assert!(
            argv.iter().any(|x| x == "debconf-set-selections"),
            "{argv:?}"
        );
        assert!(
            !String::from_utf8_lossy(input).contains(PW),
            "password leaked into {argv:?}"
        );
    }
    assert_eq!(st.len(), 2);
    fn walk(p: &Path, f: &mut dyn FnMut(&Path)) {
        for e in std::fs::read_dir(p).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() && !p.is_symlink() {
                walk(&p, f)
            } else {
                f(&p)
            }
        }
    }
    walk(&dir, &mut |p| {
        if let Ok(t) = std::fs::read_to_string(p) {
            assert!(!t.contains(PW), "{}", p.display());
        }
    });
    assert!(!serde_json::to_string(&j).unwrap().contains(PW));
}

#[test]
fn account_is_created_by_pikko_not_calamares() {
    let (dir, h) = rig("who", R3_MOUNTS);
    run_configure(&h, &dir, &mut journal(), Some(PW)).unwrap();
    let u = h.called("useradd");
    assert_eq!(u.len(), 1);
    assert_eq!(
        &u[0][..3],
        ["chroot", dir.join("t").to_str().unwrap(), "useradd"]
    );
    assert_eq!(u[0].last().unwrap(), "asha");
    // Calamares's users module is a view only: no settings file puts it in exec.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut stack = vec![root];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            if p.is_dir() && name != "target" && name != "spikes" && !p.is_symlink() {
                stack.push(p);
            } else if name == "settings.conf" {
                let t = std::fs::read_to_string(&p).unwrap_or_default();
                if let Some((_, exec)) = t.split_once("exec:") {
                    let exec = exec.split("- show:").next().unwrap_or("");
                    assert!(
                        !exec.contains("users"),
                        "{} runs users in exec",
                        p.display()
                    );
                }
            }
        }
    }
}

#[test]
fn configure_after_resume_with_new_password_succeeds() {
    let (dir, h) = rig("resume", R3_MOUNTS);
    // First run stopped after step 2 (names), before the account.
    let mut j = journal();
    j.current = Some((StageId::Configure, 2));
    run_configure(&h, &dir, &mut j, Some("a-new-password-Yt4$")).unwrap();
    let st = h.0.stdins.borrow();
    let pws: Vec<_> = st
        .iter()
        .filter(|(a, _)| a.iter().any(|x| x == "chpasswd"))
        .collect();
    assert_eq!(pws.len(), 1);
    assert_eq!(pws[0].1, b"asha:a-new-password-Yt4$\n".to_vec());
    assert!(h.called("useradd").len() == 1);
    // Steps 1 and 2 were not run again.
    assert!(!dir.join("t/etc/fstab").exists());
    assert!(!dir.join("t/etc/hostname").exists());
    // Done: the stage finished.
    assert!(j.done.contains(&StageId::Configure));
}

#[test]
fn account_password_is_set_again_even_when_the_account_step_was_finished() {
    let (dir, h) = rig("resume2", R3_MOUNTS);
    let mut j = journal();
    j.current = Some((StageId::Configure, 5));
    run_configure(&h, &dir, &mut j, Some("second-password-Kd8%")).unwrap();
    assert_eq!(
        h.0.stdins.borrow()[0].1,
        b"asha:second-password-Kd8%\n".to_vec()
    );
}

#[test]
fn configure_pauses_without_the_password() {
    let (dir, h) = rig("nopw", R3_MOUNTS);
    let r = run_configure(&h, &dir, &mut journal(), None);
    assert_eq!(
        r,
        Err(StageError::Paused(PauseReason::NeedSecrets(vec![
            SecretKind::AccountPassword
        ])))
    );
    assert!(h.calls().is_empty());
}

#[test]
fn bad_account_input_is_refused_before_anything_starts() {
    let h = script(|_| (0, String::new()));
    let d = tmp("bad");
    assert!(create_account(&h, &d, "Root:x", "n", PW).is_err());
    assert!(create_account(&h, &d, "asha", "n", "a\nb").is_err());
    assert!(create_account(&h, &d, "asha", "n", "").is_err());
    assert!(h.calls().is_empty());
}

#[test]
fn valid_login_rejects_the_live_session_name() {
    assert!(!valid_login("pikko"));
    assert!(valid_login("pikko2"));
    assert!(valid_login("asha"));
    assert!(valid_login("_svc-1"));
    assert!(!valid_login(""));
    assert!(!valid_login("Asha"));
    assert!(!valid_login("1asha"));
    assert!(!valid_login(&"a".repeat(33)));
}

#[test]
fn create_account_refuses_pikko_before_running_anything() {
    let dir = tmp("pikko-login");
    let h = script(|_| (0, String::new()));
    assert!(create_account(&h, &dir, "pikko", "Plutos", PW).is_err());
    assert!(h.calls().is_empty(), "{:?}", h.calls());
}

fn adjtime_after(name: &str, mode: Mode, ptable_dump: &str) -> Option<String> {
    let (dir, h) = rig(name, R3_MOUNTS);
    let mut j = journal();
    j.mode = mode;
    j.original.ptable_dump = ptable_dump.into();
    run_configure(&h, &dir, &mut j, Some(PW)).unwrap();
    std::fs::read_to_string(dir.join("t/etc/adjtime")).ok()
}

const MS_BASIC_DATA: &str = "type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7";

#[test]
fn rtc_is_local_time_beside_windows_and_utc_when_replacing() {
    let beside = adjtime_after(
        "rtc-beside",
        Mode::Beside {
            windows_node: "/dev/loop0p2".into(),
            linux_mb: 1,
        },
        "",
    )
    .expect("Beside always has Windows");
    assert_eq!(beside.lines().nth(2), Some("LOCAL"), "{beside}");
    let replace = adjtime_after(
        "rtc-replace",
        Mode::Replace {
            disk_id: "d".into(),
            typed_name: "x".into(),
        },
        MS_BASIC_DATA,
    );
    assert_eq!(replace, None, "Replace wipes Windows: the clock stays UTC");
}

#[test]
fn rtc_in_advanced_mode_follows_the_original_partition_types() {
    let with = adjtime_after("rtc-adv-win", Mode::Advanced, MS_BASIC_DATA)
        .expect("Microsoft partitions were on the drive");
    assert_eq!(with.lines().nth(2), Some("LOCAL"));
    let without = adjtime_after(
        "rtc-adv-linux",
        Mode::Advanced,
        "type=0FC63DAF-8483-4772-8E79-3D69D8478F99",
    );
    assert_eq!(without, None);
}

#[test]
fn test_builds_are_off_unless_the_person_asked() {
    let (dir, h) = rig("testing-off", R3_MOUNTS);
    run_configure(&h, &dir, &mut journal(), Some(PW)).unwrap();
    assert!(
        !dir.join("t/etc/apt/sources.list.d/pikko-testing.sources")
            .exists()
    );
    assert!(
        !dir.join("t/etc/apt/apt.conf.d/54pikko-testing-channel")
            .exists()
    );
}

#[test]
fn get_test_builds_turns_the_testing_channel_on_in_the_new_system() {
    let (dir, h) = rig("testing-on", R3_MOUNTS);
    let list = dir.join("t/etc/apt/sources.list.d");
    std::fs::create_dir_all(&list).unwrap();
    std::fs::write(
        list.join("pikko.sources"),
        "Types: deb\nURIs: https://apt.example.test/pikko\nSuites: stable\nComponents: main\nSigned-By: /etc/apt/keyrings/pikko.gpg\n",
    )
    .unwrap();
    let mut j = journal();
    j.answers.testing = true;
    run_configure(&h, &dir, &mut j, Some(PW)).unwrap();
    let src = std::fs::read_to_string(list.join("pikko-testing.sources")).unwrap();
    assert!(
        src.contains("\nURIs: https://apt.example.test/pikko\n"),
        "{src}"
    );
    assert!(
        src.contains("\nSuites: testing\n") && !src.contains("Suites: stable"),
        "{src}"
    );
    assert!(
        src.contains("\nSigned-By: /etc/apt/keyrings/pikko.gpg\n"),
        "{src}"
    );
    let conf =
        std::fs::read_to_string(dir.join("t/etc/apt/apt.conf.d/54pikko-testing-channel")).unwrap();
    assert!(
        conf.contains("\"origin=Pikko,codename=testing\";"),
        "{conf}"
    );
    // The stable source is the package's, and stays as it was.
    assert!(
        std::fs::read_to_string(list.join("pikko.sources"))
            .unwrap()
            .contains("Suites: stable")
    );
}

#[test]
fn the_testing_answer_is_optional_in_an_old_journal() {
    let json = r#"{"locale":"en_US.UTF-8","keyboard":"us","timezone":"UTC","hostname":"h","login":"asha","full_name":"A","picture":null,"encrypt":false}"#;
    let a: Answers = serde_json::from_str(json).unwrap();
    assert!(!a.testing && !a.drivers);
}
