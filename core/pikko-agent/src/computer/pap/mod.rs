//! The Plutos Agent Protocol (PAP) between agentd and the on-screen helper:
//! the types both sides share (F29). The helper depends on this crate, not
//! the reverse, so they live here.
//!
//! - [`wire`]: `PapRead`, `PapScope`, `PapConfig` and `PapUpdate`, the
//!   requests and answer of `InputHelper::pap_read` and `pap_config`.
//! - [`config`]: `PapSettings`, the `[pap]` values agentd uses itself.

pub mod config;
pub mod wire;

pub use config::PapSettings;
pub use wire::{CANT_READ_TREES, PapConfig, PapRead, PapScope, PapUpdate};
