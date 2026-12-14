//! The installer: what the disk looks like, what we would do to it, the
//! plain-words reasons we refuse, and the stage engine that does it with a
//! journal on the ESP so a stopped install can carry on.

pub mod boot;
pub mod checks;
pub mod cli;
pub mod disk;
pub mod guard;
pub mod journal;
pub mod plan;
pub mod progress;
pub mod refusal;
pub mod secrets;
pub mod stages;
pub mod system;

pub use boot::Bootloader;
pub use checks::{
    CheckContext, CheckReport, ReadOnly, checks, disk_labels, is_read_only, probe_disk, probe_disks,
};
pub use disk::{DiskSetup, rollback_to_windows};
pub use guard::{
    FailureReport, Guard, Inhibit, MediumWatch, PowerWatch, RollbackOutcome, StickPolicy,
    failure_report, failure_report_at,
};
pub use journal::{
    Answers, ESP_JOURNAL, InstallJournal, JOURNAL_VERSION, LAYOUT_VERSION, OriginalFacts,
    plan_hash, resume_detect,
};
pub use plan::{
    BOOT_MB, DiskFacts, DiskOp, ESP_MB, Encrypted, FreeExtent, Layout, MIN_LINUX_MB, Mode,
    PartFacts, PartKind, PartitionPlan, Role, SUBVOLS, Table, plan,
};
pub use progress::Progress;
pub use refusal::Refusal;
pub use secrets::{SecretKind, Secrets};
pub use stages::{Ctx, Engine, PauseReason, Resume, Stage, StageError, StageId, resume_verdict};
pub use system::{Configure, CopySystem};
