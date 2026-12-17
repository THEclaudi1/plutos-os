//! The notification history (design 9.2.7): a panel ([`super::panel`],
//! with its lifetime rules: hidden on close, its view freed 60 s later)
//! opened by the menu bar's clock or Super+N (`ToggleNotifications`). It
//! shows every notification in memory, grouped by app, with each one's
//! actions, Dismiss, and Clear all. The page is `pikko://shell/history/`;
//! the host sends it the `history` event when it opens and on every change.
//! Notification text is outside text: plain text, text nodes only, and
//! never sent to agentd.

/// The layer-shell namespace of the history panel.
pub const NAMESPACE: &str = "pikko-notifications";
