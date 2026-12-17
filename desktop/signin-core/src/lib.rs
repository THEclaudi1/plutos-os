//! Pure logic for Pikko sign-in: idle, lock reconciliation, sleep gate and
//! "while you slept" cards. No I/O; the shell and lock process drive it.

pub mod crash;
pub mod firstrun;
pub mod idle;
pub mod lockview;
pub mod sleep;
pub mod slept;
pub mod users;
pub mod words;
