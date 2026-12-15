//! PAP node ids for what the helper reads: one u64 per source object,
//! allocated per session and never reused.

use std::collections::HashMap;

/// A source is forgotten when this many reads in a row didn't see it: if it
/// comes back, it is a new object to the helper and gets a new id. Task 4
/// keeps the mirrors of the last 8 reads, so an id in any of them still
/// names the same object.
pub const KEEP_READS: u64 = 8;

/// What a node stands for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SourceKey {
    /// An AT-SPI object: its app's unique bus name and its object path.
    Atspi { bus: String, path: String },
    /// A compositor window (`CompWindow::id`). The window node is keyed by
    /// it, so it keeps its id whether it is read or hidden whole.
    Window { id: u32 },
    /// The desktop tree's root.
    Desktop,
    /// The one window node that stands for everything while a system prompt
    /// is open.
    SystemPrompt,
    /// The `index`-th protected rectangle the shell's guard named.
    Protected { index: usize },
}

/// A helper's first node id is random in `[FIRST_ID_LOW, FIRST_ID_HIGH)`:
/// short in a ref (`#70213`, at most 10 digits), and far from any other
/// boot's, so a ref the model kept from before a helper restart names
/// nothing in the new tree rather than some other node.
pub const FIRST_ID_LOW: u64 = 1 << 16;
pub const FIRST_ID_HIGH: u64 = 1 << 32;
/// Ids count up past `FIRST_ID_HIGH` as far as this, the largest integer a
/// JSON number holds exactly (2^53 - 1), then start again at
/// `FIRST_ID_LOW`, skipping any id still in use.
pub const MAX_ID: u64 = (1 << 53) - 1;

/// A random u64, new each time the helper starts (and each call).
pub fn boot_random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    h.write_u128(now);
    h.write_u32(std::process::id());
    h.finish()
}

/// Hands out node ids. The same source keeps its id from read to read; an id
/// is never handed out twice while its source is remembered, and 0 never
/// (it means "no node" in a frame).
#[derive(Debug)]
pub struct IdAlloc {
    next: u64,
    /// The ids came round past `MAX_ID`: a new one must be checked against
    /// those in use.
    wrapped: bool,
    /// The source's id and the read that last saw it.
    ids: HashMap<SourceKey, (u64, u64)>,
    read: u64,
}

impl Default for IdAlloc {
    fn default() -> Self {
        IdAlloc::new()
    }
}

impl IdAlloc {
    /// Ids start at a random value in `[FIRST_ID_LOW, FIRST_ID_HIGH)`.
    pub fn new() -> IdAlloc {
        IdAlloc::starting_at(FIRST_ID_LOW + boot_random() % (FIRST_ID_HIGH - FIRST_ID_LOW))
    }

    /// Ids start at `first` (tests), kept within 1..=MAX_ID.
    pub fn starting_at(first: u64) -> IdAlloc {
        IdAlloc {
            next: first.clamp(1, MAX_ID),
            wrapped: false,
            ids: HashMap::new(),
            read: 0,
        }
    }

    /// The id of `source`, a new one if it has none.
    pub fn id_for(&mut self, source: SourceKey) -> u64 {
        let read = self.read;
        if let Some((id, seen)) = self.ids.get_mut(&source) {
            *seen = read;
            return *id;
        }
        let id = self.take_next();
        self.ids.insert(source, (id, read));
        id
    }

    fn take_next(&mut self) -> u64 {
        loop {
            let id = self.next;
            if id >= MAX_ID {
                self.next = FIRST_ID_LOW;
                self.wrapped = true;
            } else {
                self.next = id + 1;
            }
            if !self.wrapped || !self.ids.values().any(|(used, _)| *used == id) {
                return id;
            }
        }
    }

    /// A read is over: sources unseen for `KEEP_READS` reads are forgotten,
    /// so memory stays bounded however long the session runs.
    pub fn end_read(&mut self) {
        let read = self.read;
        self.ids.retain(|_, (_, seen)| read - *seen < KEEP_READS);
        self.read += 1;
    }

    /// How many sources have an id now.
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(path: &str) -> SourceKey {
        SourceKey::Atspi {
            bus: ":1.1".into(),
            path: path.into(),
        }
    }

    #[test]
    fn ids_start_somewhere_new_each_boot() {
        let firsts: Vec<u64> = (0..4).map(|_| IdAlloc::new().id_for(key("/a"))).collect();
        for f in &firsts {
            assert!((FIRST_ID_LOW..FIRST_ID_HIGH).contains(f), "{f}");
        }
        assert!(
            firsts.windows(2).any(|w| w[0] != w[1]),
            "four boots, one first id: {firsts:?}"
        );
    }

    #[test]
    fn ids_count_up_to_the_json_safe_limit_then_skip_those_in_use() {
        let mut ids = IdAlloc::starting_at(FIRST_ID_HIGH - 1);
        assert_eq!(ids.id_for(key("/a")), FIRST_ID_HIGH - 1);
        assert_eq!(ids.id_for(key("/b")), FIRST_ID_HIGH, "past 2^32 is fine");

        let mut ids = IdAlloc::starting_at(MAX_ID - 1);
        assert_eq!(ids.id_for(key("/a")), MAX_ID - 1);
        assert_eq!(ids.id_for(key("/b")), MAX_ID);
        assert_eq!(ids.id_for(key("/c")), FIRST_ID_LOW, "then round again");
        // An id still in use is skipped.
        let mut ids = IdAlloc::starting_at(FIRST_ID_LOW);
        assert_eq!(ids.id_for(key("/low")), FIRST_ID_LOW);
        ids.next = MAX_ID;
        assert_eq!(ids.id_for(key("/max")), MAX_ID);
        assert_eq!(ids.id_for(key("/next")), FIRST_ID_LOW + 1);
        assert!(IdAlloc::starting_at(u64::MAX).id_for(key("/a")) <= MAX_ID);
        assert_eq!(IdAlloc::starting_at(0).id_for(key("/a")), 1);
    }

    #[test]
    fn ids_start_at_one_and_differ() {
        let mut ids = IdAlloc::starting_at(1);
        assert_eq!(ids.id_for(key("/a")), 1);
        assert_eq!(ids.id_for(SourceKey::Window { id: 1 }), 2);
        assert_eq!(ids.id_for(key("/a")), 1);
    }

    #[test]
    fn a_source_seen_every_read_is_kept_and_an_unseen_one_is_forgotten() {
        let mut ids = IdAlloc::starting_at(1);
        let a = ids.id_for(key("/a"));
        let b = ids.id_for(key("/b"));
        for _ in 0..KEEP_READS - 1 {
            ids.end_read();
            assert_eq!(ids.id_for(key("/a")), a);
        }
        // "/b" was last seen KEEP_READS - 1 reads ago: still kept.
        ids.end_read();
        assert_eq!(ids.len(), 2);
        assert_eq!(ids.id_for(key("/a")), a);
        ids.end_read();
        // Now KEEP_READS reads in a row missed it.
        assert_eq!(ids.len(), 1);
        let b2 = ids.id_for(key("/b"));
        assert!(b2 != b && b2 != a);
    }
}
