//! The Plutos Agent Protocol (PAP) in the helper: what it reads, as PAP
//! nodes. Stage 1 has one source, the AT-SPI bridge (`bridge`); node ids
//! come from `ids`. The merged desktop tree and `PapRead` are Task 4's.

pub mod bridge;
pub mod ids;
