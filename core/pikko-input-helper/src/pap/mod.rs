//! The Plutos Agent Protocol (PAP) in the helper: what it reads, as PAP
//! nodes. Stage 1 has one source, the AT-SPI bridge (`bridge`); node ids
//! come from `ids`. `desktop` merges every window into one desktop tree and
//! keeps the trees it sent; `serve` answers `PapRead` with frames.
//! `interim` takes Plutos's own apps' and shell's trees on a socket (stage
//! 2 only); `invoke` has them do named actions (Task 17).

pub mod bridge;
pub mod desktop;
pub mod ids;
pub mod interim;
pub mod invoke;
pub mod serve;
