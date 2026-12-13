//! Test harness (feature `fault-injection`) for the disk stages: runs the real
//! `SavePtable`, `CreatePartitions`, `Format` and `MountTarget` against a loop
//! device with the real programs, and logs every argv started (never stdin
//! contents). Used only by `os/docker/install-tests/`. Never name a real disk.
//!
//!   install-disk-harness run --disk DEV --size-mb N --esp DIR --target DIR \
//!       --windows-node NODE --linux-mb N --argv-log FILE [--encrypt --secret-file F] \
//!       [--fail-copy] [--claim-free-mb N] [--settle "argv..."]...
//!   install-disk-harness rollback --disk DEV --esp DIR --target DIR --argv-log FILE \
//!       [--settle "argv..."]...
//!   install-disk-harness failure --disk DEV --esp DIR --target DIR --argv-log FILE \
//!       [--settle "argv..."]...
//!       the failure report (plan Task 29) for the saved journal: roll back where allowed,
//!       save the log next to the journal, print the words.
//!
//! PIKKO_INSTALL_KILL_AT=<StageId>[:<units>] exits 137 like a power cut.

use pikko_install::disk::rollback;
use pikko_install::*;
use pikko_os_core::{Runner, SystemRunner};
use std::io::{self, Write};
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

struct FailCopy;

impl Stage for FailCopy {
    fn id(&self) -> StageId {
        StageId::CopySystem
    }
    fn needs(&self, _: &InstallJournal) -> &'static [SecretKind] {
        &[]
    }
    fn run(&self, _: &mut Ctx, _: u64) -> Result<(), StageError> {
        Err(StageError::Failed("test: the copy failed".into()))
    }
    fn safe_point(&self) -> bool {
        false
    }
}

struct Args(Vec<String>);

impl Args {
    fn get(&self, k: &str) -> Option<String> {
        let i = self.0.iter().position(|a| a == k)?;
        self.0.get(i + 1).cloned()
    }
    fn all(&self, k: &str) -> Vec<String> {
        self.0
            .windows(2)
            .filter(|w| w[0] == k)
            .map(|w| w[1].clone())
            .collect()
    }
    fn has(&self, k: &str) -> bool {
        self.0.iter().any(|a| a == k)
    }
    fn need(&self, k: &str) -> String {
        self.get(k).unwrap_or_else(|| panic!("missing {k}"))
    }
}

fn settle(a: &Args) -> Vec<Vec<String>> {
    a.all("--settle")
        .iter()
        .map(|s| s.split_whitespace().map(String::from).collect())
        .collect()
}

fn answers(encrypt: bool) -> Answers {
    Answers {
        locale: "en_US.UTF-8".into(),
        keyboard: "us".into(),
        timezone: "UTC".into(),
        hostname: "pikko".into(),
        login: "tester".into(),
        full_name: "Tester".into(),
        picture: None,
        encrypt,
        drivers: false,
        testing: false,
    }
}

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let cmd = raw.first().cloned().expect("run | rollback");
    let a = Args(raw);
    let disk = a.need("--disk");
    assert!(
        disk.starts_with("/dev/loop"),
        "the harness only works on loop devices"
    );
    let esp = PathBuf::from(a.need("--esp"));
    let target = PathBuf::from(a.need("--target"));
    let jpath = esp.join(ESP_JOURNAL);
    let runner = Logging {
        log: PathBuf::from(a.need("--argv-log")),
    };
    match cmd.as_str() {
        "run" => {
            let size_mb: u64 = a.need("--size-mb").parse().unwrap();
            let mode = Mode::Beside {
                windows_node: a.need("--windows-node"),
                linux_mb: a.need("--linux-mb").parse().unwrap(),
            };
            let encrypt = a.has("--encrypt");
            let mut j = match InstallJournal::load(&jpath).unwrap() {
                Some(j) => j,
                None => {
                    let mut facts = probe_disk(&runner, &disk, "image", size_mb, false);
                    facts.uefi_boot = true;
                    let dump = runner.run(&["sfdisk", "-d", &disk]).unwrap();
                    InstallJournal::new(
                        mode.clone(),
                        OriginalFacts {
                            disk_id: disk.clone(),
                            disk_size_mb: size_mb,
                            ptable_dump: String::from_utf8_lossy(&dump.stdout).into_owned(),
                        },
                        answers(encrypt),
                        0,
                    )
                }
            };
            // The plan comes from the facts saved on the first run (R13): once our
            // partitions exist the free extent is gone, and a resumed run must
            // not re-plan from the changed disk.
            let facts_path = jpath.with_file_name("harness-facts.json");
            let facts: DiskFacts = match std::fs::read_to_string(&facts_path) {
                Ok(t) => serde_json::from_str(&t).unwrap(),
                Err(_) => {
                    let mut f = probe_disk(&runner, &disk, "image", size_mb, false);
                    f.uefi_boot = true;
                    // Test only: say the free extent is bigger than it is, to prove
                    // the stage itself refuses when the disk has less.
                    if let Some(n) = a.get("--claim-free-mb") {
                        f.free[0].size_mb = n.parse().unwrap();
                    }
                    std::fs::create_dir_all(jpath.parent().unwrap()).unwrap();
                    std::fs::write(&facts_path, serde_json::to_string(&f).unwrap()).unwrap();
                    f
                }
            };
            let plan = match plan(&mode, &facts) {
                Ok(p) => p,
                Err(r) => {
                    println!("REFUSED {}", r.words());
                    std::process::exit(4);
                }
            };
            let mut setup = DiskSetup::new(&disk, plan, &target);
            setup.top_dir = PathBuf::from(format!("{}.top", target.display()));
            setup.settle = settle(&a);
            let mut stages = setup.stages();
            if a.has("--fail-copy") {
                stages.push(Box::new(FailCopy));
            }
            let mut e = Engine::new(stages, Box::new(runner), jpath);
            if let Some(f) = a.get("--secret-file") {
                let pw = std::fs::read_to_string(f).unwrap();
                e.secrets_mut().set(SecretKind::LuksPassphrase, pw);
            }
            match e.run(&mut j, &|_| {}) {
                Ok(()) => println!("RUN OK"),
                Err(err) => {
                    println!("RUN STOPPED {err:?}");
                    std::process::exit(3);
                }
            }
        }
        "rollback" | "failure" => {
            let j = InstallJournal::load(&jpath)
                .unwrap()
                .expect("no journal to roll back");
            // Rollback only needs to know this is not an Advanced install.
            let plan = PartitionPlan {
                ops: vec![
                    DiskOp::SavePtable,
                    DiskOp::Create {
                        role: Role::Boot,
                        size_mb: Some(1),
                    },
                ],
                layout: Layout {
                    subvols: SUBVOLS,
                    boot_mb: BOOT_MB,
                    region: None,
                    reuse_esp: None,
                },
            };
            let mut setup = DiskSetup::new(&disk, plan, &target);
            setup.top_dir = PathBuf::from(format!("{}.top", target.display()));
            setup.settle = settle(&a);
            if cmd == "failure" {
                let err = StageError::Failed("test: the copy failed".into());
                let notes = ["test note: the copy stage failed".to_string()];
                let rep = failure_report(&setup, &runner, &jpath, &j, &err, &notes);
                println!("FAILURE rollback={:?}", rep.rollback);
                println!(
                    "FAILURE log={}",
                    rep.log_on_esp
                        .map_or("none".into(), |p| p.display().to_string())
                );
                println!("FAILURE words={}", rep.words);
                return;
            }
            match rollback(&setup, &runner, &jpath, &j) {
                Ok(()) => println!("ROLLBACK OK"),
                Err(e) => {
                    println!("ROLLBACK FAILED {e:?}");
                    std::process::exit(3);
                }
            }
        }
        other => panic!("unknown command {other}"),
    }
}
