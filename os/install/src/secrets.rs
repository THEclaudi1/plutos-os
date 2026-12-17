//! Secrets the installer needs while it runs. They live in memory only: they
//! arrive from the Calamares shim over stdin or an inherited descriptor, are
//! wiped when dropped, are never serialised and never printed (R11).

use zeroize::Zeroizing;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretKind {
    AccountPassword,
    LuksPassphrase,
}

/// Deliberately has no `Serialize`, no `Clone` and a `Debug` that prints nothing.
///
/// ```compile_fail
/// fn needs_serialize<T: serde::Serialize>() {}
/// needs_serialize::<pikko_install::Secrets>();
/// ```
///
/// ```compile_fail
/// fn needs_clone<T: Clone>() {}
/// needs_clone::<pikko_install::Secrets>();
/// ```
#[derive(Default)]
pub struct Secrets {
    account_password: Option<Zeroizing<String>>,
    luks_passphrase: Option<Zeroizing<String>>,
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secrets(..)")
    }
}

impl Secrets {
    fn slot(&mut self, k: SecretKind) -> &mut Option<Zeroizing<String>> {
        match k {
            SecretKind::AccountPassword => &mut self.account_password,
            SecretKind::LuksPassphrase => &mut self.luks_passphrase,
        }
    }

    pub fn set(&mut self, k: SecretKind, value: String) {
        *self.slot(k) = Some(Zeroizing::new(value));
    }

    pub fn has(&self, k: SecretKind) -> bool {
        self.get(k).is_some()
    }

    pub fn get(&self, k: SecretKind) -> Option<&str> {
        match k {
            SecretKind::AccountPassword => self.account_password.as_deref().map(String::as_str),
            SecretKind::LuksPassphrase => self.luks_passphrase.as_deref().map(String::as_str),
        }
    }
}
