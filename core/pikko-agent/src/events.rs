//! Events for clients that `Subscribe`: the cloud being used, the "This
//! device only" switch, and changes made or put back. They let the desktop's
//! AI indicator show the truth, whichever client caused it.
//!
//! Events never carry what the person typed, file names or key material:
//! only on/off states, change ids and the short fixed summary of a change.

use std::sync::{Arc, Mutex};

use tokio::sync::broadcast;

use crate::ipc::Response;

pub struct EventHub {
    tx: broadcast::Sender<Response>,
    /// Cloud requests out right now. `CloudUse` is published when this
    /// leaves or returns to zero, so overlapping requests never end it early.
    cloud_users: Mutex<usize>,
}

impl Default for EventHub {
    fn default() -> Self {
        EventHub::new()
    }
}

impl EventHub {
    /// Events kept for a subscriber that isn't reading; one that falls further
    /// behind gets a fresh `Status` instead.
    pub const CAPACITY: usize = 64;

    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(Self::CAPACITY);
        EventHub {
            tx,
            cloud_users: Mutex::new(0),
        }
    }

    /// Sends an event to every subscriber. Nobody listening is fine.
    pub fn publish(&self, r: Response) {
        let _ = self.tx.send(r);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Response> {
        self.tx.subscribe()
    }

    /// Marks a cloud request as out until the returned value is dropped,
    /// however the request ends (answered, failed, or abandoned).
    pub fn cloud_use(self: &Arc<Self>) -> CloudUse {
        let mut n = self.cloud_users.lock().unwrap_or_else(|e| e.into_inner());
        *n += 1;
        if *n == 1 {
            // Published under the lock, so a start and an end can't swap places.
            self.publish(Response::CloudUse { active: true });
        }
        CloudUse(self.clone())
    }

    /// True while any cloud request is out.
    pub fn cloud_in_use(&self) -> bool {
        *self.cloud_users.lock().unwrap_or_else(|e| e.into_inner()) > 0
    }
}

/// One cloud request in use; see [`EventHub::cloud_use`].
pub struct CloudUse(Arc<EventHub>);

impl Drop for CloudUse {
    fn drop(&mut self) {
        let mut n = self.0.cloud_users.lock().unwrap_or_else(|e| e.into_inner());
        *n = n.saturating_sub(1);
        if *n == 0 {
            self.0.publish(Response::CloudUse { active: false });
        }
    }
}
