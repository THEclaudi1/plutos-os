//! Host-issued tokens: how an app page refers to a file, folder or drive.
//!
//! One table per window (ruling 20). A token is 128 random bits as 32 hex
//! characters, bound to one target, and stable: issuing the same target again
//! returns the same token. Tokens survive navigation and listing other
//! folders; they go when the window closes, when [`TokenTable::retain`] drops
//! their target (a drive went away), or when the table is full and they are
//! the oldest.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::path::PathBuf;

/// What a token stands for. Pages never see these, only the token.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TokenTarget {
    Path(PathBuf),
    Uri(String),
    /// A place Files shows (`home`, `recent`, `bin`, or a drive's name).
    Place(String),
}

/// The most tokens one table keeps; past it the oldest are dropped.
pub const CAP: usize = 20_000;

#[derive(Debug, Clone)]
pub struct TokenTable<T: Clone + Eq + Hash> {
    by_token: HashMap<String, (u64, T)>,
    by_target: HashMap<T, String>,
    /// Issue order: sequence number to token, oldest first.
    order: BTreeMap<u64, String>,
    next_seq: u64,
    cap: usize,
}

impl<T: Clone + Eq + Hash> Default for TokenTable<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone + Eq + Hash> TokenTable<T> {
    pub fn new() -> Self {
        Self::with_cap(CAP)
    }

    /// A table with another cap (tests); `new()` uses [`CAP`].
    pub fn with_cap(cap: usize) -> Self {
        TokenTable {
            by_token: HashMap::new(),
            by_target: HashMap::new(),
            order: BTreeMap::new(),
            next_seq: 0,
            cap: cap.max(1),
        }
    }

    pub fn len(&self) -> usize {
        self.by_token.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_token.is_empty()
    }

    /// The token for `v`, minting one the first time.
    pub fn issue(&mut self, v: T) -> String {
        if let Some(tok) = self.by_target.get(&v) {
            return tok.clone();
        }
        let tok = loop {
            let t = random_token();
            if !self.by_token.contains_key(&t) {
                break t;
            }
        };
        while self.by_token.len() >= self.cap {
            let Some((_, oldest)) = self.order.pop_first() else {
                break;
            };
            if let Some((_, target)) = self.by_token.remove(&oldest) {
                self.by_target.remove(&target);
            }
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        self.order.insert(seq, tok.clone());
        self.by_target.insert(v.clone(), tok.clone());
        self.by_token.insert(tok.clone(), (seq, v));
        tok
    }

    pub fn get(&self, tok: &str) -> Option<&T> {
        self.by_token.get(tok).map(|(_, v)| v)
    }

    pub fn forget(&mut self, tok: &str) {
        if let Some((seq, target)) = self.by_token.remove(tok) {
            self.order.remove(&seq);
            self.by_target.remove(&target);
        }
    }

    /// Keeps only the tokens whose target passes `keep`.
    pub fn retain(&mut self, keep: impl Fn(&T) -> bool) {
        let drop: Vec<String> = self
            .by_token
            .iter()
            .filter(|(_, (_, v))| !keep(v))
            .map(|(t, _)| t.clone())
            .collect();
        for t in drop {
            self.forget(&t);
        }
    }
}

fn random_token() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("the operating system has no random numbers");
    let mut s = String::with_capacity(32);
    for byte in b {
        s.push_str(&format!("{byte:02x}"));
    }
    s
}
