//! `SavePtable`: the partition table as it was, next to the journal on the ESP
//! (and, if the person offered another drive, a copy there). Read-only on the disk.

use super::{DiskSetup, PTABLE_DUMP, fail, run_ok, write_atomic};
use crate::journal::InstallJournal;
use crate::secrets::SecretKind;
use crate::stages::{Ctx, Stage, StageError, StageId};

pub struct SavePtable(pub DiskSetup);

impl Stage for SavePtable {
    fn id(&self) -> StageId {
        StageId::SavePtable
    }

    fn needs(&self, _: &InstallJournal) -> &'static [SecretKind] {
        &[]
    }

    fn run(&self, ctx: &mut Ctx, _resume_from: u64) -> Result<(), StageError> {
        let setup = &self.0;
        // The table as it was when the plan was made wins; a fresh dump only
        // when the journal has none. Never overwrite what is already saved.
        let body = if ctx.journal.original.ptable_dump.trim().is_empty() {
            match run_ok(ctx.runner, &["sfdisk", "-d", &setup.disk], None) {
                Ok(o) => String::from_utf8_lossy(&o.stdout).into_owned(),
                // Replace on a blank drive: there is no table to save (and nothing to put back).
                Err(_) if setup.replace() => {
                    ctx.log("the drive has no partition table to save");
                    String::new()
                }
                Err(e) => return Err(e),
            }
        } else {
            ctx.journal.original.ptable_dump.clone()
        };
        let path = ctx.journal_path.with_file_name(PTABLE_DUMP);
        if !path.exists() && !body.trim().is_empty() {
            write_atomic(&path, &body)
                .map_err(|e| fail(format!("could not save the table: {e}")))?;
        }
        if let Some(extra) = setup.copy_to.as_ref().filter(|_| !body.trim().is_empty()) {
            write_atomic(&extra.join(PTABLE_DUMP), &body)
                .map_err(|e| fail(format!("could not copy the saved table: {e}")))?;
        }
        ctx.log("saved the partition table");
        Ok(())
    }

    fn safe_point(&self) -> bool {
        true
    }
}
