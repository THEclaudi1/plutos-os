//! Test harness (feature `fault-injection`) for the guards. Used only by
//! `os/docker/install-tests/t_hard.sh`.
//!
//!   install-guard-harness inhibit --secs N
//!       takes the sleep lock through logind, prints `INHIBIT HELD`, holds it N seconds.
//!   install-guard-harness guarded-run --esp DIR --medium NODE [--unit-ms N] [--units N]
//!       runs four stub stages with the journal under DIR (a stand-in for the ESP) and a
//!       `MediumWatch` on NODE; every start of a stage is appended to DIR/runs.log.
//!       Prints `PIKKO T ...` lines the host test waits for; exit 3 when paused.

use pikko_install::guard::MediumWatch;
use pikko_install::*;
use pikko_os_core::SystemRunner;
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

struct Args(Vec<String>);

impl Args {
    fn get(&self, k: &str) -> Option<String> {
        let i = self.0.iter().position(|a| a == k)?;
        self.0.get(i + 1).cloned()
    }
    fn need(&self, k: &str) -> String {
        self.get(k).unwrap_or_else(|| panic!("missing {k}"))
    }
}

/// Logs every start (`<stage> <from-unit>`) to a file that survives the run,
/// reports three units, and sleeps between them so a test can pull the stick.
struct Mark {
    id: StageId,
    runs_log: PathBuf,
    unit_ms: u64,
    units: u64,
}

impl Stage for Mark {
    fn id(&self) -> StageId {
        self.id
    }
    fn needs(&self, _: &InstallJournal) -> &'static [SecretKind] {
        &[]
    }
    fn run(&self, ctx: &mut Ctx, from: u64) -> Result<(), StageError> {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.runs_log)
            .map_err(|e| StageError::Failed(e.to_string()))?;
        writeln!(f, "{} {from}", self.id.name()).map_err(|e| StageError::Failed(e.to_string()))?;
        f.sync_all()
            .map_err(|e| StageError::Failed(e.to_string()))?;
        println!("PIKKO T STAGE {} from {from}", self.id.name());
        for u in (from + 1)..=self.units {
            std::thread::sleep(Duration::from_millis(self.unit_ms));
            println!("PIKKO T UNIT {} {u}", self.id.name());
            ctx.report(u)?;
        }
        println!("PIKKO T STAGE {} done", self.id.name());
        Ok(())
    }
    fn safe_point(&self) -> bool {
        true
    }
}

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let cmd = raw.first().cloned().expect("inhibit | guarded-run");
    let a = Args(raw);
    match cmd.as_str() {
        "inhibit" => {
            let secs: u64 = a.need("--secs").parse().unwrap();
            let mut lock = Inhibit::acquire().expect("the sleep lock");
            println!("INHIBIT HELD");
            std::thread::sleep(Duration::from_secs(secs));
            assert!(lock.held(), "the lock process ended early");
            println!("INHIBIT STILL HELD");
        }
        "guarded-run" => {
            let esp = PathBuf::from(a.need("--esp"));
            let medium = a.need("--medium");
            let unit_ms: u64 = a.get("--unit-ms").map_or(500, |v| v.parse().unwrap());
            let units: u64 = a.get("--units").map_or(3, |v| v.parse().unwrap());
            let jpath = esp.join(ESP_JOURNAL);
            let mut j = match Engine::resume_detect(std::slice::from_ref(&esp)) {
                Some(j) => {
                    let done: Vec<&str> = j.done.iter().map(|s| s.name()).collect();
                    println!("PIKKO T RESUMING done={}", done.join(","));
                    j
                }
                None => {
                    let j = InstallJournal::new(
                        Mode::Replace {
                            disk_id: "stub".into(),
                            typed_name: "stub".into(),
                        },
                        OriginalFacts {
                            disk_id: "stub".into(),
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
                    );
                    j.save(&jpath).expect("journal");
                    println!("PIKKO T FRESH");
                    j
                }
            };
            let stages: Vec<Box<dyn Stage>> = [
                StageId::Checks,
                StageId::SavePtable,
                StageId::CreatePartitions,
                StageId::Format,
            ]
            .into_iter()
            .map(|id| {
                Box::new(Mark {
                    id,
                    runs_log: esp.join("runs.log"),
                    unit_ms,
                    units,
                }) as Box<dyn Stage>
            })
            .collect();
            let mut e = Engine::new(stages, Box::new(SystemRunner), jpath)
                .with_guards(vec![Box::new(MediumWatch::new("/", medium))]);
            match e.run(&mut j, &|_| {}) {
                Ok(()) => println!("PIKKO T RUN OK"),
                Err(StageError::Paused(why)) => {
                    println!("PIKKO T PAUSED {why:?}");
                    std::process::exit(3);
                }
                Err(err) => {
                    println!("PIKKO T FAILED {err:?}");
                    std::process::exit(4);
                }
            }
        }
        other => panic!("unknown command {other}"),
    }
}
