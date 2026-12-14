//! Test harness (feature `fault-injection`) for `CopySystem` and `Configure`:
//! runs the real stages with the real programs and logs every argv started
//! (never stdin contents). Used only by `os/docker/install-tests/`.
//!
//!   install-system-harness run --journal FILE --target DIR --squashfs FILE --work DIR \
//!       --argv-log FILE --chunk-mb N --stages copy|configure|both \
//!       [--nm-source DIR] [--password-stdin]
//!
//! The password, when given, is read from this process's stdin, the way the
//! Calamares shim hands it over. PIKKO_INSTALL_KILL_AT=<StageId>[:<units>]
//! exits 137 like a power cut.

use pikko_install::*;
use pikko_os_core::{Runner, SystemRunner};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::Output;

struct Logging {
    log: PathBuf,
}

impl Logging {
    fn note(&self, line: String) {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log)
            .expect("argv log");
        writeln!(f, "{line}").expect("argv log");
    }
}

impl Runner for Logging {
    fn run(&self, argv: &[&str]) -> io::Result<Output> {
        self.note(argv.join(" "));
        SystemRunner.run(argv)
    }
    fn run_with_stdin(&self, argv: &[&str], stdin: &[u8]) -> io::Result<Output> {
        self.note(format!("{} <stdin {} bytes>", argv.join(" "), stdin.len()));
        SystemRunner.run_with_stdin(argv, stdin)
    }
}

fn get(raw: &[String], k: &str) -> Option<String> {
    let i = raw.iter().position(|a| a == k)?;
    raw.get(i + 1).cloned()
}

fn need(raw: &[String], k: &str) -> String {
    get(raw, k).unwrap_or_else(|| panic!("missing {k}"))
}

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    assert_eq!(
        raw.first().map(String::as_str),
        Some("run"),
        "usage: run ..."
    );
    let target = PathBuf::from(need(&raw, "--target"));
    let jpath = PathBuf::from(need(&raw, "--journal"));
    let runner = Logging {
        log: PathBuf::from(need(&raw, "--argv-log")),
    };
    let mut j = match InstallJournal::load(&jpath).unwrap() {
        Some(j) => j,
        None => InstallJournal::new(
            Mode::Advanced,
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
        ),
    };
    let which = need(&raw, "--stages");
    let mut stages: Vec<Box<dyn Stage>> = vec![];
    if which == "copy" || which == "both" {
        let mut c = CopySystem::new(PathBuf::from(need(&raw, "--squashfs")), target.clone());
        c.work = PathBuf::from(need(&raw, "--work"));
        c.chunk_mb = need(&raw, "--chunk-mb").parse().unwrap();
        stages.push(Box::new(c));
    }
    if which == "configure" || which == "both" {
        let mut c = Configure::new(target.clone());
        if let Some(n) = get(&raw, "--nm-source") {
            c.nm_source = PathBuf::from(n);
        }
        stages.push(Box::new(c));
    }
    let mut e = Engine::new(stages, Box::new(runner), jpath);
    if raw.iter().any(|a| a == "--password-stdin") {
        let mut pw = String::new();
        io::stdin().read_to_string(&mut pw).unwrap();
        e.secrets_mut().set(SecretKind::AccountPassword, pw);
    }
    let res = e.run(&mut j, &|_| {});
    for l in e.log() {
        println!("log: {l}");
    }
    match res {
        Ok(()) => println!("RUN OK"),
        Err(err) => {
            println!("RUN STOPPED {err:?}");
            std::process::exit(3);
        }
    }
}
