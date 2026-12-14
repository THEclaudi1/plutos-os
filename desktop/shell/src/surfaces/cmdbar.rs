//! The command bar (design 9.2.8): a panel ([`super::panel`]) opened by
//! Super+Space (`ToggleCommandBar`) or the dock's All apps, over everything
//! on the screen in use (the compositor's choice: the one under the
//! pointer), holding the keyboard exclusively while open. The page is
//! `pikko://shell/cmdbar/`.
//!
//! Unlike the other panels, its view is kept [`KEEP`] after it is first
//! opened (opened again within that time it comes back at once), then
//! freed as soon as it is closed; the next open loads the page again.
//! Esc closes it from the host's side (seen before the page), unless the
//! page has said its Actions menu (or snippet editor) is open: then the
//! page closes that, and the host closes the bar anyway if the page doesn't
//! answer within `pikko_shell_core::cmdbar::ESC_GRACE`, or at a second Esc
//! within a second (a hung page never keeps the keyboard). Super+Space
//! closes it too.
//!
//! Its modes: All (apps, files, settings, commands, the calculator),
//! Clipboard (the history the Wayland worker keeps, `crate::wl::clip`),
//! Snippets (`pikko_shell_core::snippets`), Windows (the toplevels the
//! worker tracks, acted on with `WindowsAct`) and AI chat.
//!
//! What is typed and what is found stay in the shell: queries, results,
//! clipboard contents, snippets and window titles never go to agentd or
//! the network. Only AI chat talks to agentd, and only with what is typed
//! in it (`agent_ask`; the answer is the reply). Results are opened only by
//! the tokens the host issued with its latest results
//! (`pikko_shell_core::launcher::ResultTokens`); clipboard items, snippets
//! and windows only by the ids in the host's current lists.

use std::time::Duration;

/// The layer-shell namespace of the command bar.
pub const NAMESPACE: &str = "pikko-command-bar";

/// How long the command bar keeps its view after it is first opened.
pub const KEEP: Duration = Duration::from_secs(300);

/// [`KEEP`]; with test hooks, `PIKKO_CMDBAR_KEEP_S` (1 to 600 seconds)
/// when set, so the rig need not wait five minutes.
pub fn keep() -> Duration {
    #[cfg(feature = "test-hooks")]
    if let Some(s) = std::env::var("PIKKO_CMDBAR_KEEP_S")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|s| (1..=600).contains(s))
    {
        return Duration::from_secs(s);
    }
    KEEP
}
