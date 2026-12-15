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

/// Hands out node ids. The same source keeps its id from read to read; an id
/// is never handed out twice, and 0 never (it means "no node" in a frame).
#[derive(Debug)]
pub struct IdAlloc {
    next: u64,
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
    pub fn new() -> IdAlloc {
        IdAlloc {
            next: 1,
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
        let id = self.next;
        self.next += 1;
        self.ids.insert(source, (id, read));
        id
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
    fn ids_start_at_one_and_differ() {
        let mut ids = IdAlloc::new();
        assert_eq!(ids.id_for(key("/a")), 1);
        assert_eq!(ids.id_for(SourceKey::Window { id: 1 }), 2);
        assert_eq!(ids.id_for(key("/a")), 1);
    }

    #[test]
    fn a_source_seen_every_read_is_kept_and_an_unseen_one_is_forgotten() {
        let mut ids = IdAlloc::new();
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
