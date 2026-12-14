use crate::library::Track;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

#[derive(Debug, Clone)]
pub struct Queue {
    tracks: Vec<Track>,
    index: usize,
    pub repeat: Repeat,
}

impl Queue {
    pub fn new(tracks: Vec<Track>) -> Self {
        Queue {
            tracks,
            index: 0,
            repeat: Repeat::Off,
        }
    }

    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// Where the current song sits in the queue.
    pub fn position(&self) -> usize {
        self.index
    }

    pub fn current(&self) -> Option<&Track> {
        self.tracks.get(self.index)
    }

    /// Natural advance. Repeat One stays on the current track; Repeat All
    /// wraps; Off stops at the end (returns None and stays on the last track).
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<&Track> {
        if self.tracks.is_empty() {
            return None;
        }
        match self.repeat {
            Repeat::One => {}
            Repeat::All => self.index = (self.index + 1) % self.tracks.len(),
            Repeat::Off => {
                if self.index + 1 >= self.tracks.len() {
                    return None;
                }
                self.index += 1;
            }
        }
        self.current()
    }

    /// Step back; at the start it wraps only with Repeat All.
    pub fn previous(&mut self) -> Option<&Track> {
        if self.tracks.is_empty() {
            return None;
        }
        if self.index > 0 {
            self.index -= 1;
        } else if self.repeat == Repeat::All {
            self.index = self.tracks.len() - 1;
        }
        self.current()
    }

    /// Jump to position `i`; out-of-range is refused and nothing changes.
    pub fn jump(&mut self, i: usize) -> Option<&Track> {
        if i >= self.tracks.len() {
            return None;
        }
        self.index = i;
        self.current()
    }

    /// Deterministic shuffle; the current track becomes first.
    pub fn shuffle(&mut self, seed: u64) {
        if self.tracks.len() < 2 {
            return;
        }
        let cur = self.tracks.remove(self.index.min(self.tracks.len() - 1));
        let mut state = seed;
        let mut next = move || {
            // splitmix64
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };
        for i in (1..self.tracks.len()).rev() {
            let j = (next() % (i as u64 + 1)) as usize;
            self.tracks.swap(i, j);
        }
        self.tracks.insert(0, cur);
        self.index = 0;
    }
}
