//! Which native prompt cards are open, so `org.pikkoos.Shell1`'s
//! `SystemPromptOpen` property can say whether any is (SP2's computer
//! control stops while a person is answering a system prompt).

/// What a prompt card is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PromptKind {
    /// A Wi-Fi password from NetworkManager.
    WifiPassword,
    /// polkit: an app wants to make a system change.
    SystemChange,
    /// The keyring asks for the login password to unlock.
    KeyringUnlock,
    /// The keyring asks for a yes or no.
    KeyringConfirm,
}

/// The open cards, by id. Ids are never reused within one registry.
#[derive(Debug, Default)]
pub struct PromptRegistry {
    next: u64,
    open: Vec<(u64, PromptKind)>,
}

impl PromptRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// A card of `kind` opened; the id to close it with.
    pub fn open(&mut self, kind: PromptKind) -> u64 {
        self.next += 1;
        self.open.push((self.next, kind));
        self.next
    }

    /// The card `id` closed. An unknown or already closed id changes nothing.
    pub fn close(&mut self, id: u64) {
        self.open.retain(|(i, _)| *i != id);
    }

    /// Whether any card is open.
    pub fn any_open(&self) -> bool {
        !self.open.is_empty()
    }
}
