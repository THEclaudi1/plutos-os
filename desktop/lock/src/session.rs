//! Monitors and lock windows. `MonitorSource` has two implementations (GDK's
//! monitor list through the lock instance, and under test-hooks a FIFO of
//! `add NAME` / `remove NAME` lines) behind one tested [`reconcile`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gtk4::gdk;
use gtk4::prelude::*;
use gtk4_session_lock::Instance;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MonitorEvent {
    Add(String),
    Remove(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Create(String),
    Destroy(String),
    Nothing,
}

/// Updates the list of covered outputs for one event.
pub fn reconcile(have: &mut Vec<String>, ev: &MonitorEvent) -> Action {
    match ev {
        MonitorEvent::Add(n) if !have.contains(n) => {
            have.push(n.clone());
            have.sort();
            Action::Create(n.clone())
        }
        MonitorEvent::Remove(n) if have.contains(n) => {
            have.retain(|h| h != n);
            Action::Destroy(n.clone())
        }
        _ => Action::Nothing,
    }
}

/// Parses one FIFO line: `add NAME` or `remove NAME`.
#[cfg(any(test, feature = "test-hooks"))]
pub fn parse_fake(line: &str) -> Option<MonitorEvent> {
    let (verb, name) = line.trim().split_once(' ')?;
    let name = name.trim();
    if name.is_empty() || name.contains(char::is_whitespace) {
        return None;
    }
    match verb {
        "add" => Some(MonitorEvent::Add(name.to_owned())),
        "remove" => Some(MonitorEvent::Remove(name.to_owned())),
        _ => None,
    }
}

pub type Sink = Rc<dyn Fn(MonitorEvent)>;

pub trait MonitorSource {
    /// Starts reporting events to `sink` on the main loop.
    fn watch(&self, sink: Sink);
}

pub fn name_of(m: &gdk::Monitor) -> String {
    m.connector().map(|c| c.to_string()).unwrap_or_default()
}

/// GDK's monitors: the lock instance's `monitor` signal reports each output
/// (at lock time and when one appears while locked); the display's monitor
/// list reports the ones that go.
pub struct GdkMonitors {
    pub instance: Instance,
    pub known: Rc<RefCell<HashMap<String, gdk::Monitor>>>,
}

impl MonitorSource for GdkMonitors {
    fn watch(&self, sink: Sink) {
        let known = self.known.clone();
        let add = sink.clone();
        self.instance.connect_monitor(move |_, monitor| {
            let name = name_of(monitor);
            known.borrow_mut().insert(name.clone(), monitor.clone());
            add(MonitorEvent::Add(name));
        });
        let Some(display) = gdk::Display::default() else {
            return;
        };
        let known = self.known.clone();
        display
            .monitors()
            .connect_items_changed(move |list, _, _, _| {
                let now: Vec<String> = (0..list.n_items())
                    .filter_map(|i| list.item(i).and_downcast::<gdk::Monitor>())
                    .map(|m| name_of(&m))
                    .collect();
                let gone: Vec<String> = known
                    .borrow()
                    .keys()
                    .filter(|k| !now.contains(k))
                    .cloned()
                    .collect();
                for name in gone {
                    known.borrow_mut().remove(&name);
                    sink(MonitorEvent::Remove(name));
                }
            });
    }
}

/// Test hooks: monitors named by lines in a FIFO. They exist only in the
/// model (the outputs the lock says it covers); no extra surface is made.
#[cfg(feature = "test-hooks")]
pub struct FakeMonitors(pub std::path::PathBuf);

#[cfg(feature = "test-hooks")]
impl MonitorSource for FakeMonitors {
    fn watch(&self, sink: Sink) {
        use std::io::BufRead;
        let (tx, rx) = async_channel::unbounded::<MonitorEvent>();
        let path = self.0.clone();
        std::thread::spawn(move || {
            loop {
                // Opening a FIFO for reading waits for a writer.
                let Ok(f) = std::fs::File::open(&path) else {
                    return;
                };
                for line in std::io::BufReader::new(f).lines().map_while(Result::ok) {
                    if let Some(ev) = parse_fake(&line)
                        && tx.send_blocking(ev).is_err()
                    {
                        return;
                    }
                }
            }
        });
        gtk4::glib::MainContext::default().spawn_local(async move {
            while let Ok(ev) = rx.recv().await {
                sink(ev);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconcile_adds_once_and_removes_once() {
        let mut have = Vec::new();
        assert_eq!(
            reconcile(&mut have, &MonitorEvent::Add("B".into())),
            Action::Create("B".into())
        );
        assert_eq!(
            reconcile(&mut have, &MonitorEvent::Add("A".into())),
            Action::Create("A".into())
        );
        assert_eq!(
            reconcile(&mut have, &MonitorEvent::Add("A".into())),
            Action::Nothing
        );
        assert_eq!(have, ["A", "B"]);
        assert_eq!(
            reconcile(&mut have, &MonitorEvent::Remove("A".into())),
            Action::Destroy("A".into())
        );
        assert_eq!(
            reconcile(&mut have, &MonitorEvent::Remove("A".into())),
            Action::Nothing
        );
        assert_eq!(have, ["B"]);
    }

    #[test]
    fn fake_lines() {
        assert_eq!(
            parse_fake("add X-1\n"),
            Some(MonitorEvent::Add("X-1".into()))
        );
        assert_eq!(
            parse_fake("remove X-1"),
            Some(MonitorEvent::Remove("X-1".into()))
        );
        assert_eq!(parse_fake("add"), None);
        assert_eq!(parse_fake("add a b"), None);
        assert_eq!(parse_fake("move a"), None);
    }
}
