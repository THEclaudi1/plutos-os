//! Messages between the `pikko` client and the daemon live in `pikko-ipc`;
//! they are re-exported here so existing paths keep working.

use std::path::PathBuf;

pub use pikko_ipc::*;

/// The default socket on this machine, if one can be worked out.
pub fn default_socket_path() -> Option<PathBuf> {
    crate::paths::default_socket().ok()
}
