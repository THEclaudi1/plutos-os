//! The Plutos Agent Protocol (PAP) between agentd and the on-screen helper:
//! the types both sides share (F29). The helper depends on this crate, not
//! the reverse, so they live here.
//!
//! - [`wire`]: `PapRead`, `PapScope`, `PapConfig` and `PapUpdate`, the
//!   requests and answer of `InputHelper::pap_read` and `pap_config`; and
//!   `PapInvoke` and `PapInvokeOutcome`, of `pap_invoke` (Task 17).
//! - [`config`]: `PapSettings`, the `[pap]` values agentd uses itself.
//! - [`read`]: `computer.node.read_text`, answered from agentd's own copy
//!   of the tree.

pub mod config;
pub mod read;
pub mod wire;

pub use config::PapSettings;
pub use read::{CANT_READ_FIELD, MAX_READ_CHARS, read_text};
pub use wire::{
    CANT_INVOKE, CANT_READ_TREES, CHANGED, INVOKE_ANSWER_WITHIN, INVOKE_INPUT_BY,
    MAX_INVOKE_TIMEOUT_MS, PapConfig, PapInvoke, PapInvokeOutcome, PapRead, PapScope, PapUpdate,
};
