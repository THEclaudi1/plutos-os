//! Test harness (feature `fault-injection`): runs fake stages against a
//! journal under the given ESP folder, so PIKKO_INSTALL_KILL_AT can really
//! exit 137 and the test can resume in a new process.

use pikko_install::*;
use pikko_os_core::Recorder;
use std::path::PathBuf;

struct Fake(StageId);

impl Stage for Fake {
    fn id(&self) -> StageId {
        self.0
    }
    fn needs(&self, _: &InstallJournal) -> &'static [SecretKind] {
        &[]
    }
    fn run(&self, ctx: &mut Ctx, _from: u64) -> Result<(), StageError> {
        if self.0 == StageId::CopySystem {
            for u in [50, 100, 150] {
                ctx.report(u)?;
            }
        }
        Ok(())
    }
    fn safe_point(&self) -> bool {
        true
    }
}

fn main() {
    let esp = PathBuf::from(std::env::args().nth(1).expect("ESP folder"));
    let path = esp.join(ESP_JOURNAL);
    let mut j = match InstallJournal::load(&path).unwrap() {
        Some(j) => j,
        None => InstallJournal::new(
            Mode::Advanced,
            OriginalFacts {
                disk_id: "d".into(),
                disk_size_mb: 1,
                ptable_dump: String::new(),
            },
            Answers {
                locale: "en_US.UTF-8".into(),
                keyboard: "us".into(),
                timezone: "UTC".into(),
                hostname: "h".into(),
                login: "u".into(),
                full_name: "U".into(),
                picture: None,
                encrypt: false,
                drivers: false,
                testing: false,
            },
            0,
        ),
    };
    let ids = [
        StageId::Checks,
        StageId::SavePtable,
        StageId::CreatePartitions,
        StageId::Format,
        StageId::MountTarget,
        StageId::CopySystem,
        StageId::Configure,
        StageId::Bootloader,
        StageId::Finish,
    ];
    let stages = ids
        .iter()
        .map(|&i| Box::new(Fake(i)) as Box<dyn Stage>)
        .collect();
    let mut e = Engine::new(stages, Box::new(Recorder::new()), path);
    e.run(&mut j, &|_| {}).unwrap();
}
