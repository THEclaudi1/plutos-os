//! What "it" is in "cancel it": what the request before this one set.
//!
//! Only the very next request of the same asker can mean it, and only for ten minutes. After
//! anything else was asked, "it" is more likely about that.

use std::future::Future;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use super::One;
use crate::asker;

const KEPT: Duration = Duration::from_secs(10 * 60);
/// A phone can give itself any name, so this has an end.
const MOST_ASKERS: usize = 64;

tokio::task_local! {
    static RUNNING: Running;
}

/// The request that runs.
#[derive(Debug, Clone)]
struct Running {
    who: Who,
    number: u64,
    /// Whether the screen is locked.
    locked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Who {
    Here,
    /// A phone, by its name.
    Phone(Option<String>),
}

#[derive(Debug, Default)]
pub struct Memory(Mutex<Vec<Asker>>);

#[derive(Debug)]
struct Asker {
    who: Who,
    /// The number of its newest request.
    number: u64,
    set: Option<Set>,
}

/// What one request set.
#[derive(Debug)]
struct Set {
    number: u64,
    at: SystemTime,
    locked: bool,
    ones: Vec<One>,
}

/// Whether what runs now belongs to a request that was counted already.
pub fn in_a_request() -> bool {
    RUNNING.try_with(|_| ()).is_ok()
}

impl Memory {
    fn lock(&self) -> MutexGuard<'_, Vec<Asker>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs the next request of whoever asks now.
    pub async fn request<F: Future>(&self, locked: bool, run: F) -> F::Output {
        let running = self.begin(locked);
        RUNNING.scope(running, run).await
    }

    fn begin(&self, locked: bool) -> Running {
        let who = if asker::is_remote() {
            Who::Phone(asker::current())
        } else {
            Who::Here
        };
        let mut askers = self.lock();
        // Whoever asked last stands last, and the first one goes when there are too many.
        let mut asker = match askers.iter().position(|a| a.who == who) {
            Some(i) => askers.remove(i),
            None => Asker {
                who,
                number: 0,
                set: None,
            },
        };
        asker.number += 1;
        let running = Running {
            who: asker.who.clone(),
            number: asker.number,
            locked,
        };
        if askers.len() == MOST_ASKERS {
            askers.remove(0);
        }
        askers.push(asker);
        running
    }

    /// The running request set this.
    pub fn set(&self, one: One) {
        let Ok(running) = RUNNING.try_with(Running::clone) else {
            return;
        };
        let mut askers = self.lock();
        let Some(asker) = askers.iter_mut().find(|a| a.who == running.who) else {
            return;
        };
        match &mut asker.set {
            Some(set) if set.number == running.number => set.ones.push(one),
            // A model that took its time: something newer was set meanwhile.
            Some(set) if set.number > running.number => {}
            set => {
                *set = Some(Set {
                    number: running.number,
                    at: SystemTime::now(),
                    locked: running.locked,
                    ones: vec![one],
                });
            }
        }
    }

    /// What the request before the running one set. While the screen is locked, only what was set
    /// there: the one who asks may not be the one who set the rest.
    pub fn it(&self) -> Vec<One> {
        self.it_at(SystemTime::now())
    }

    fn it_at(&self, now: SystemTime) -> Vec<One> {
        let Ok(running) = RUNNING.try_with(Running::clone) else {
            return Vec::new();
        };
        let askers = self.lock();
        let asker = askers.iter().find(|a| a.who == running.who);
        let set = asker.and_then(|a| a.set.as_ref()).filter(|set| {
            set.number + 1 == running.number
                && (set.locked || !running.locked)
                && now.duration_since(set.at).is_ok_and(|age| age <= KEPT)
        });
        set.map(|set| set.ones.clone()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::ClockKind;

    fn one(id: u32) -> One {
        One {
            kind: ClockKind::Timer,
            id,
            title: "10 minute timer".into(),
        }
    }

    async fn sets(m: &Memory, locked: bool, ids: &[u32]) {
        m.request(locked, async { ids.iter().for_each(|id| m.set(one(*id))) })
            .await;
    }

    async fn it(m: &Memory, locked: bool) -> Vec<u32> {
        m.request(locked, async { m.it().iter().map(|o| o.id).collect() })
            .await
    }

    #[tokio::test]
    async fn it_is_what_the_request_before_set() {
        let m = Memory::default();
        assert!(it(&m, false).await.is_empty());
        sets(&m, false, &[1, 2]).await;
        assert_eq!(it(&m, false).await, [1, 2]);
        // That was the next request, so now it is over.
        assert!(it(&m, false).await.is_empty());
        sets(&m, false, &[3]).await;
        sets(&m, false, &[]).await;
        assert!(it(&m, false).await.is_empty(), "something else was asked");
        // Outside of a request there is nothing to remember, and nobody to ask.
        m.set(one(4));
        assert!(m.it().is_empty() && it(&m, false).await.is_empty());
    }

    #[tokio::test]
    async fn every_asker_has_an_own_it() {
        let m = Memory::default();
        let phone = |name: &str| Some(name.to_owned());
        sets(&m, false, &[1]).await;
        asker::remote(phone("Pixel"), sets(&m, false, &[2])).await;
        // A phone without a readable name isn't this computer.
        assert!(asker::remote(None, it(&m, false)).await.is_empty());
        assert!(
            asker::remote(phone("iPhone"), it(&m, false))
                .await
                .is_empty()
        );
        assert_eq!(asker::remote(phone("Pixel"), it(&m, false)).await, [2]);
        assert_eq!(it(&m, false).await, [1]);
        for n in 0..200 {
            asker::remote(Some(n.to_string()), sets(&m, false, &[n])).await;
        }
        assert_eq!(m.lock().len(), MOST_ASKERS);
    }

    #[tokio::test]
    async fn on_the_lock_screen_it_is_only_what_was_set_there() {
        let m = Memory::default();
        sets(&m, false, &[1]).await;
        assert!(it(&m, true).await.is_empty());
        sets(&m, true, &[2]).await;
        assert_eq!(it(&m, true).await, [2]);
        sets(&m, true, &[3]).await;
        assert_eq!(it(&m, false).await, [3]);
    }

    #[tokio::test]
    async fn it_is_forgotten_after_ten_minutes() {
        let m = Memory::default();
        sets(&m, false, &[1]).await;
        m.request(false, async {
            let now = SystemTime::now();
            assert_eq!(m.it_at(now + KEPT - Duration::from_secs(5)).len(), 1);
            assert!(m.it_at(now + KEPT + Duration::from_secs(5)).is_empty());
            // The clock was put back.
            assert!(m.it_at(now - Duration::from_secs(3600)).is_empty());
        })
        .await;
    }

    #[tokio::test]
    async fn a_slow_request_does_not_replace_what_a_newer_one_set() {
        let m = Memory::default();
        // The first one sets something only after the second one did.
        m.request(false, async {
            sets(&m, false, &[2]).await;
            m.set(one(1));
        })
        .await;
        assert_eq!(it(&m, false).await, [2]);
    }
}
