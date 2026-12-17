//! The Pikko (preview) session: `pikko-session` supervises labwc, and
//! `pikko-session-start` (labwc's startup command) gives ordinary apps a
//! restricted Wayland socket, hands the real one only to trusted units, and
//! starts `pikko-session.target`.

pub mod compose;
pub mod env;
pub mod seccontext;
pub mod systemd;
