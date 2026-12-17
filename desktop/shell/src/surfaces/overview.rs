//! The overview (design 9.2.9, board Overview): a full-screen panel
//! ([`super::panel`]) opened by Super+Tab (`ToggleOverview`) or the dock's
//! Overview button, on the screen in use (the compositor's choice: the one
//! under the pointer), holding the keyboard exclusively while open. The page
//! is `pikko://shell/overview/`. Its view is freed as soon as it closes (0
//! at rest): `panel::frees_at_once`.
//!
//! It shows the shell-owned spaces as icon and title tiles (labwc has no
//! window capture, ruling 6), "Group my windows by app" (or "Sort my windows
//! into spaces" when agentd lists `local_model`) and "Go back in time", the
//! assistant's changes of today. Super+Tab and Esc close it.
//!
//! Window titles stay in the shell and are plain text on the page. Only a
//! sort with an on-device model sends titles and app names anywhere (to
//! that model, never the cloud) and only on the press of the button
//! (`crate::services::overview`). Putting a change back asks first on the
//! page, then sends one `agent_undo` for an id the latest timeline listed.

/// The layer-shell namespace of the overview.
pub const NAMESPACE: &str = "pikko-overview";
