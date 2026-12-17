//! What every sub-project 7 app module shares (Task 26).
//!
//! The apps implement SP5's `AppBackend` in the `pikko-app` host; this crate
//! holds the parts that are the same for all of them and that matter for
//! safety:
//!
//! - [`invoker`]: the only way a module asks agentd for a tool, with a fixed
//!   list per app, checked against `pikko_ipc::INVOCABLE` before any write.
//! - [`approval`]: an approval agentd raises is shown by the shell's dock,
//!   never by an app window; the module only waits to hear how it ended.
//! - [`dialogs`] and [`tokens`]: native file choosers that hand the page a
//!   token, never a path, and the one place a token becomes a path.
//! - [`chunks`]: how anything over the 64 KB bridge cap (a document body)
//!   goes up, in order, with every limit checked before bytes are kept.
//!
//! Nothing here is given to a web page: pages hold tokens and ids only.
#![allow(
    clippy::collapsible_if,
    clippy::needless_range_loop,
    clippy::type_complexity
)]

pub mod approval;
pub mod chunks;
pub mod dialogs;
pub mod invoker;
pub mod notify;
pub mod tokens;

pub use approval::{ApprovalError, NeedsApproval, Settlement};
pub use chunks::{Assembler, ChunkError, UploadId};
pub use invoker::{InvokeError, InvokeReply, Invoker};
