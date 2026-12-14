//! `pikko-bootctl`: fixed subcommands only.
//!
//!   pikko-bootctl restart-into-windows [--no-reboot]
//!   pikko-bootctl status [--json]
//!
//! `restart-into-windows` makes the next start (and only that one) go to
//! Windows: on UEFI with `efibootmgr --bootnext <Windows entry>`, otherwise,
//! or if the firmware has no Windows entry, with `grub-reboot windows`. It then
//! restarts the computer unless `--no-reboot` is given. It runs through the
//! polkit action `org.pikkoos.bootctl` (`pkexec`), so it needs root; `status`
//! only reads. Nothing else is ever started and no other argument is accepted.

use pikko_install::boot::efi::{self, BootState};
use pikko_os_core::{Runner, SystemRunner};
use std::io::Write;
use std::path::PathBuf;

const GRUBENV: &str = "/boot/grub/grubenv";
/// The id of the Windows entry in Pikko's GRUB menu (`pikko-install`'s `grub.cfg`).
const GRUB_WINDOWS_ID: &str = "windows";

#[derive(Debug, PartialEq, Eq)]
enum Cmd {
    Restart { reboot: bool },
    Status { json: bool },
}

fn parse_args(args: &[String]) -> Result<Cmd, String> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["restart-into-windows"] => Ok(Cmd::Restart { reboot: true }),
        ["restart-into-windows", "--no-reboot"] => Ok(Cmd::Restart { reboot: false }),
        ["status"] => Ok(Cmd::Status { json: false }),
        ["status", "--json"] => Ok(Cmd::Status { json: true }),
        _ => {
            Err("usage: pikko-bootctl restart-into-windows [--no-reboot] | status [--json]".into())
        }
    }
}

struct Env {
    uefi: bool,
    is_root: bool,
    grubenv: PathBuf,
}

#[derive(Debug, PartialEq, Eq)]
enum Next {
    Windows,
    Other,
    None,
}

impl Next {
    fn word(&self) -> &'static str {
        match self {
            Next::Windows => "windows",
            Next::Other => "other",
            Next::None => "none",
        }
    }
}

struct Facts {
    windows_found: bool,
    next: Next,
    /// How a restart into Windows would be arranged.
    method: Option<&'static str>,
}

fn grubenv_value(env: &Env, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(&env.grubenv).ok()?;
    text.lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn firmware(env: &Env, r: &dyn Runner) -> Option<BootState> {
    env.uefi.then(|| efi::read_state(r).ok()).flatten()
}

fn facts(env: &Env, r: &dyn Runner) -> Facts {
    let st = firmware(env, r);
    let win_num = st.as_ref().and_then(|s| s.windows().map(|e| e.num));
    let grub_ok = env.grubenv.exists();
    let next = match (&st, st.as_ref().and_then(|s| s.next)) {
        (Some(_), Some(n)) if Some(n) == win_num => Next::Windows,
        (Some(_), Some(_)) => Next::Other,
        _ => match grubenv_value(env, "next_entry").as_deref() {
            Some(GRUB_WINDOWS_ID) => Next::Windows,
            Some(_) => Next::Other,
            None => Next::None,
        },
    };
    let method = if win_num.is_some() {
        Some("bootnext")
    } else if grub_ok {
        Some("grub-reboot")
    } else {
        None
    };
    Facts {
        windows_found: win_num.is_some() || grub_ok,
        next,
        method,
    }
}

fn status(env: &Env, r: &dyn Runner, json: bool, out: &mut dyn Write) -> i32 {
    let f = facts(env, r);
    let text = if json {
        serde_json::json!({
            "uefi": env.uefi,
            "windows_found": f.windows_found,
            "can_restart_into_windows": f.method.is_some(),
            "method": f.method,
            "next": f.next.word(),
        })
        .to_string()
    } else {
        format!(
            "uefi={}\nwindows_found={}\nmethod={}\nnext={}",
            if env.uefi { "yes" } else { "no" },
            if f.windows_found { "yes" } else { "no" },
            f.method.unwrap_or("none"),
            f.next.word()
        )
    };
    let _ = writeln!(out, "{text}");
    0
}

fn arrange(env: &Env, r: &dyn Runner) -> Result<&'static str, String> {
    if let Some(st) = firmware(env, r)
        && let Some(w) = st.windows()
    {
        let num = format!("{:04X}", w.num);
        let ok = r
            .run(&["efibootmgr", "--bootnext", &num])
            .is_ok_and(|o| o.status.success());
        if ok {
            let now = firmware(env, r);
            if now.and_then(|s| s.next) == Some(w.num) {
                return Ok("bootnext");
            }
        }
    }
    if env.grubenv.exists() {
        let ok = r
            .run(&["grub-reboot", GRUB_WINDOWS_ID])
            .is_ok_and(|o| o.status.success());
        if ok && grubenv_value(env, "next_entry").as_deref() == Some(GRUB_WINDOWS_ID) {
            return Ok("grub-reboot");
        }
    }
    Err("Windows could not be set up to start next. Nothing was changed.".into())
}

fn restart(
    env: &Env,
    r: &dyn Runner,
    reboot: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    if !env.is_root {
        let _ = writeln!(
            err,
            "This needs administrator rights; run it through pkexec."
        );
        return 1;
    }
    match arrange(env, r) {
        Err(e) => {
            let _ = writeln!(err, "{e}");
            1
        }
        Ok(method) => {
            let _ = writeln!(
                out,
                "Windows will start next time ({method}), and only that once."
            );
            if reboot
                && !r
                    .run(&["systemctl", "reboot"])
                    .is_ok_and(|o| o.status.success())
            {
                let _ = writeln!(
                    err,
                    "The computer could not be restarted; Windows is still set to start next."
                );
                return 1;
            }
            0
        }
    }
}

fn run(
    args: &[String],
    env: &Env,
    r: &dyn Runner,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    match parse_args(args) {
        Err(u) => {
            let _ = writeln!(err, "{u}");
            2
        }
        Ok(Cmd::Status { json }) => status(env, r, json, out),
        Ok(Cmd::Restart { reboot }) => restart(env, r, reboot, out, err),
    }
}

fn main() {
    let Ok(args) = std::env::args_os()
        .skip(1)
        .map(|a| a.into_string())
        .collect::<Result<Vec<_>, _>>()
    else {
        eprintln!("usage: pikko-bootctl restart-into-windows [--no-reboot] | status [--json]");
        std::process::exit(2);
    };
    let env = Env {
        uefi: std::path::Path::new("/sys/firmware/efi").exists(),
        // SAFETY: geteuid has no preconditions.
        is_root: unsafe { libc::geteuid() } == 0,
        grubenv: PathBuf::from(GRUBENV),
    };
    std::process::exit(run(
        &args,
        &env,
        &SystemRunner,
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::io;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{ExitStatus, Output};

    /// A pretend efibootmgr plus a recorder of every program started.
    struct Fake {
        calls: RefCell<Vec<Vec<String>>>,
        next: RefCell<Option<u16>>,
        windows: bool,
        grubenv: Option<PathBuf>,
    }

    impl Fake {
        fn new(windows: bool) -> Fake {
            Fake {
                calls: RefCell::default(),
                next: RefCell::new(None),
                windows,
                grubenv: None,
            }
        }
        fn started(&self, prog: &str) -> usize {
            self.calls.borrow().iter().filter(|c| c[0] == prog).count()
        }
    }

    impl Runner for Fake {
        fn run(&self, argv: &[&str]) -> io::Result<Output> {
            self.calls
                .borrow_mut()
                .push(argv.iter().map(|s| s.to_string()).collect());
            let mut text = String::new();
            match argv {
                ["efibootmgr", "-v"] => {
                    text.push_str("BootCurrent: 0003\nBootOrder: 0003,0001\n");
                    if let Some(n) = *self.next.borrow() {
                        text.push_str(&format!("BootNext: {n:04X}\n"));
                    }
                    text.push_str(
                        "Boot0003* Pikko OS\tHD(1,GPT,x)/File(\\EFI\\pikko\\shimx64.efi)\n",
                    );
                    if self.windows {
                        text.push_str("Boot0001* Windows Boot Manager\tHD(1,GPT,x)/File(\\EFI\\Microsoft\\Boot\\bootmgfw.efi)\n");
                    }
                }
                ["efibootmgr", "--bootnext", n] => {
                    *self.next.borrow_mut() = u16::from_str_radix(n, 16).ok();
                }
                ["grub-reboot", id] => {
                    if let Some(p) = &self.grubenv {
                        std::fs::write(p, format!("# GRUB Environment Block\nnext_entry={id}\n"))
                            .unwrap();
                    }
                }
                _ => {}
            }
            Ok(Output {
                status: ExitStatus::from_raw(0),
                stdout: text.into_bytes(),
                stderr: vec![],
            })
        }
    }

    fn env(uefi: bool, root: bool, grubenv: &str) -> Env {
        Env {
            uefi,
            is_root: root,
            grubenv: PathBuf::from(grubenv),
        }
    }

    fn go(args: &[&str], env: &Env, r: &Fake) -> (i32, String, String) {
        let a: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let (mut o, mut e) = (vec![], vec![]);
        let code = run(&a, env, r, &mut o, &mut e);
        (
            code,
            String::from_utf8(o).unwrap(),
            String::from_utf8(e).unwrap(),
        )
    }

    #[test]
    fn bootctl_rejects_unknown_subcommands() {
        let r = Fake::new(true);
        let e = env(true, true, "/nonexistent");
        for bad in [
            vec![],
            vec!["frobnicate"],
            vec!["restart-into-windows", "--now"],
            vec!["restart-into-windows", "0001"],
            vec!["status", "--json", "extra"],
            vec!["status", "--bootnext"],
            vec!["--help"],
            vec!["efibootmgr", "-B"],
        ] {
            let (code, _, err) = go(&bad, &e, &r);
            assert_eq!(code, 2, "{bad:?}");
            assert!(err.contains("usage"));
        }
        assert!(
            r.calls.borrow().is_empty(),
            "no program starts for a bad subcommand"
        );
    }

    #[test]
    fn restart_into_windows_sets_bootnext_once_and_status_shows_it() {
        let r = Fake::new(true);
        let e = env(true, true, "/nonexistent");
        assert!(go(&["status"], &e, &r).1.contains("next=none"));
        let (code, out, _) = go(&["restart-into-windows", "--no-reboot"], &e, &r);
        assert_eq!(code, 0, "{out}");
        assert!(
            r.calls
                .borrow()
                .iter()
                .any(|c| c == &["efibootmgr", "--bootnext", "0001"])
        );
        let (_, j, _) = go(&["status", "--json"], &e, &r);
        let v: serde_json::Value = serde_json::from_str(&j).unwrap();
        assert_eq!(v["next"], "windows");
        assert_eq!(v["method"], "bootnext");
        // The firmware clears BootNext when it is used; status then says none.
        *r.next.borrow_mut() = None;
        assert!(
            go(&["status", "--json"], &e, &r)
                .1
                .contains("\"next\":\"none\"")
        );
        assert_eq!(r.started("systemctl"), 0, "--no-reboot does not restart");
    }

    #[test]
    fn restart_reboots_unless_told_not_to() {
        let r = Fake::new(true);
        let e = env(true, true, "/nonexistent");
        assert_eq!(go(&["restart-into-windows"], &e, &r).0, 0);
        assert_eq!(r.started("systemctl"), 1);
        assert!(
            r.calls
                .borrow()
                .iter()
                .any(|c| c == &["systemctl", "reboot"])
        );
    }

    #[test]
    fn restart_needs_root_and_changes_nothing_without_it() {
        let r = Fake::new(true);
        let (code, _, err) = go(
            &["restart-into-windows"],
            &env(true, false, "/nonexistent"),
            &r,
        );
        assert_eq!(code, 1);
        assert!(err.contains("pkexec"));
        assert!(r.calls.borrow().is_empty());
    }

    #[test]
    fn grub_reboot_is_the_fallback_when_the_firmware_has_no_windows_entry() {
        let d = std::env::temp_dir().join(format!("pikko-bootctl-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let env_file = d.join("grubenv");
        std::fs::write(&env_file, "# GRUB Environment Block\ngood_root=@\n").unwrap();
        let mut r = Fake::new(false);
        r.grubenv = Some(env_file.clone());
        let e = Env {
            uefi: true,
            is_root: true,
            grubenv: env_file.clone(),
        };
        let (code, out, _) = go(&["restart-into-windows", "--no-reboot"], &e, &r);
        assert_eq!(code, 0, "{out}");
        assert!(
            r.calls
                .borrow()
                .iter()
                .any(|c| c == &["grub-reboot", "windows"])
        );
        assert!(
            !r.calls
                .borrow()
                .iter()
                .any(|c| c.get(1).map(String::as_str) == Some("--bootnext"))
        );
        assert!(
            go(&["status", "--json"], &e, &r)
                .1
                .contains("\"next\":\"windows\"")
        );
        // Not UEFI at all: same path.
        let e2 = Env { uefi: false, ..e };
        assert_eq!(go(&["status"], &e2, &r).0, 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn nothing_to_arrange_is_an_error_and_changes_nothing() {
        let r = Fake::new(false);
        let e = env(true, true, "/nonexistent/grubenv");
        let (code, _, err) = go(&["restart-into-windows"], &e, &r);
        assert_eq!(code, 1);
        assert!(err.contains("Nothing was changed"));
        assert_eq!(r.started("systemctl"), 0);
        let (_, j, _) = go(&["status", "--json"], &e, &r);
        let v: serde_json::Value = serde_json::from_str(&j).unwrap();
        assert_eq!(v["can_restart_into_windows"], false);
        assert_eq!(v["windows_found"], false);
    }

    #[test]
    fn status_only_reads() {
        let r = Fake::new(true);
        go(&["status", "--json"], &env(true, false, "/nonexistent"), &r);
        for c in r.calls.borrow().iter() {
            assert_eq!(c, &["efibootmgr", "-v"]);
        }
    }
}
