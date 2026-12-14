//! Test harness (feature `fault-injection`) for the `Bootloader` stage and
//! `verify-boot`: runs the real stage code with the real programs and logs
//! every argv started. Used only by `os/docker/install-tests/t_boot.sh`.
//!
//!   install-boot-harness files    --target DIR --argv-log FILE
//!   install-boot-harness menu     --target DIR --argv-log FILE [--extra-cmdline S]
//!   install-boot-harness firmware --esp-dev DEV [--esp-dir DIR] --argv-log FILE [--beside]
//!   install-boot-harness run      --target DIR --argv-log FILE [--extra-cmdline S] [--beside]
//!   install-boot-harness verify-boot --esp-dir DIR --argv-log FILE
//!
//! `files` and `menu` are units 1 and 2 of the stage, `firmware` is unit 3 (it
//! needs no mounted target, only the ESP's device), `run` is the whole stage
//! through the engine with the journal on the target's ESP.

use pikko_install::boot::{register_on, verify_boot};
use pikko_install::*;
use pikko_os_core::{Runner, SystemRunner};
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::Output;

struct Logging {
    log: PathBuf,
}

impl Runner for Logging {
    fn run(&self, argv: &[&str]) -> io::Result<Output> {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log)
            .expect("argv log");
        writeln!(f, "{}", argv.join(" ")).expect("argv log");
        SystemRunner.run(argv)
    }
}

fn get(raw: &[String], k: &str) -> Option<String> {
    let i = raw.iter().position(|a| a == k)?;
    raw.get(i + 1).cloned()
}

fn need(raw: &[String], k: &str) -> String {
    get(raw, k).unwrap_or_else(|| panic!("missing {k}"))
}

fn done<T>(what: &str, r: Result<T, impl std::fmt::Debug>) {
    match r {
        Ok(_) => println!("{what} OK"),
        Err(e) => {
            println!("{what} FAILED {e:?}");
            std::process::exit(3);
        }
    }
}

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let cmd = raw.first().cloned().expect("a command");
    let runner = Logging {
        log: PathBuf::from(need(&raw, "--argv-log")),
    };
    let beside = raw.iter().any(|a| a == "--beside");
    let mk = |raw: &[String]| {
        let mut b = Bootloader::new(PathBuf::from(need(raw, "--target")));
        if let Some(x) = get(raw, "--extra-cmdline") {
            b.extra_cmdline = x;
        }
        b
    };
    match cmd.as_str() {
        "files" => done("files", mk(&raw).install_files(&runner)),
        "menu" => done("menu", mk(&raw).write_menu(&runner)),
        "firmware" => done(
            "firmware",
            register_on(
                &need(&raw, "--esp-dev"),
                get(&raw, "--esp-dir").map(PathBuf::from).as_deref(),
                beside,
                &runner,
            ),
        ),
        "verify-boot" => done(
            "verify-boot",
            verify_boot(&PathBuf::from(need(&raw, "--esp-dir")), &runner),
        ),
        "run" => {
            let b = mk(&raw);
            let jpath = b.target.join("boot/efi").join(ESP_JOURNAL);
            let mode = if beside {
                Mode::Beside {
                    windows_node: "harness".into(),
                    linux_mb: 1,
                }
            } else {
                Mode::Advanced
            };
            let mut j = InstallJournal::load(&jpath).unwrap().unwrap_or_else(|| {
                InstallJournal::new(
                    mode,
                    OriginalFacts {
                        disk_id: "harness".into(),
                        disk_size_mb: 1,
                        ptable_dump: String::new(),
                    },
                    Answers {
                        locale: "en_US.UTF-8".into(),
                        keyboard: "us".into(),
                        timezone: "UTC".into(),
                        hostname: "pikko".into(),
                        login: "tester".into(),
                        full_name: "Tester".into(),
                        picture: None,
                        encrypt: false,
                        drivers: false,
                        testing: false,
                    },
                    0,
                )
            });
            let mut e = Engine::new(vec![Box::new(b)], Box::new(runner), jpath);
            let res = e.run(&mut j, &|_| {});
            for l in e.log() {
                println!("log: {l}");
            }
            done("run", res);
        }
        other => panic!("unknown command {other}"),
    }
}
