//! The stage 2 interim carrier, host side (Task 12): one surface's PAP
//! frames go to the input helper on `$XDG_RUNTIME_DIR/pikko/pap/interim.sock`
//! until the compositor carries them (stage 3; Task 22 deletes this file).
//! It lives here so both the app host and the shell use it (F14).
//!
//! - One [`InterimCarrier`] per surface, one connection each. Every message
//!   is `[u32 surface_tag][u32 len][payload]` (little endian, `len` at most
//!   [`MAX_MESSAGE`]); the tag is the carrier's own, the same on every
//!   message.
//! - The carrier speaks first: a `Hello` frame (the only place Hello frames
//!   are used, F48) whose features name the surface, `app_id=<id>` or
//!   `shell=<surface>`. The helper checks who connected (the installed
//!   `pikko-app` or `pikko-shell` only) and answers with its own Hello.
//! - Until that answer nothing is sent and the surface is not observed; with
//!   it the surface is observed (its pages snapshot their trees). A later
//!   Hello from the helper asks for everything again (observed goes off and
//!   on, so each page sends a fresh snapshot). Anything else from the
//!   helper is one `pb::Invoke` (it never starts with the frame magic).
//! - When the connection ends (the helper went, or broke a rule) the
//!   surface is no longer observed; the host tries again later
//!   ([`connect`](InterimCarrier::connect)). Dropping the carrier closes
//!   the connection, and the helper drops the surface's tree.
//! - Nothing blocks: the socket is non-blocking; bytes the helper hasn't
//!   taken yet wait, up to [`MAX_QUEUED`], and past that the connection is
//!   dropped (the helper is stuck) and made again later, with the whole
//!   tree.
//!
//! The GLib side (watching the socket, retrying) is `crate::pap_interim`;
//! this file is plain std so it is tested without GTK.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::rc::Rc;

use pap_schema::{Body, HEADER_LEN, MAGIC, MAX_PART_BYTES, decode_frame, encode_frame, pb};
use prost::Message;

use super::Carrier;

/// The socket, under `$XDG_RUNTIME_DIR`.
pub const SOCKET: &str = "pikko/pap/interim.sock";
/// The tag and length before each message.
pub const PREFIX_LEN: usize = 8;
/// The longest message: one frame of the largest part.
pub const MAX_MESSAGE: usize = HEADER_LEN + MAX_PART_BYTES;
/// Bytes that may wait for the helper before the connection is dropped.
pub const MAX_QUEUED: usize = 16 * 1024 * 1024;
/// What a surface's provider sends (its Hello).
pub const FEATURES: &[&str] = &["snapshot_parts", "text_delta"];

/// What a surface is, as its Hello says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InterimSurface {
    /// An app window, with the app's id (`org.pikkoos.Notes`).
    App(String),
    /// A shell layer surface (`dock`, `menubar`, …).
    Shell(String),
}

/// `[tag][len][payload]`; None for a payload over [`MAX_MESSAGE`].
pub fn message(tag: u32, payload: &[u8]) -> Option<Vec<u8>> {
    if payload.len() > MAX_MESSAGE {
        return None;
    }
    let len = u32::try_from(payload.len()).ok()?;
    let mut out = Vec::with_capacity(PREFIX_LEN + payload.len());
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(payload);
    Some(out)
}

/// A message's length is over the limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooBig;

/// Puts the helper's messages back together from reads of any size. It
/// holds at most one unfinished message (a length over the limit is an
/// error as soon as its prefix is in), so with reads of at most
/// [`want`](Self::want) bytes it never holds more than `PREFIX_LEN + max`.
#[derive(Debug)]
pub struct Reassembler {
    buf: Vec<u8>,
    max: usize,
}

impl Reassembler {
    pub fn new(max: usize) -> Reassembler {
        Reassembler {
            buf: Vec::new(),
            max,
        }
    }

    /// How many more bytes finish the prefix or message under way.
    pub fn want(&self) -> usize {
        if self.buf.len() < PREFIX_LEN {
            return PREFIX_LEN - self.buf.len();
        }
        (PREFIX_LEN + prefix_len(&self.buf))
            .saturating_sub(self.buf.len())
            .max(1)
    }

    /// Bytes held for an unfinished message.
    pub fn buffered(&self) -> usize {
        self.buf.len()
    }

    /// Takes `bytes`; returns the messages they finish, as (tag, payload),
    /// or Err when a length is over the limit.
    pub fn push(&mut self, mut bytes: &[u8]) -> Result<Vec<(u32, Vec<u8>)>, TooBig> {
        let mut out = Vec::new();
        while !bytes.is_empty() {
            let need = if self.buf.len() < PREFIX_LEN {
                PREFIX_LEN - self.buf.len()
            } else {
                PREFIX_LEN + prefix_len(&self.buf) - self.buf.len()
            };
            let take = need.min(bytes.len());
            self.buf.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
            if self.buf.len() < PREFIX_LEN {
                continue;
            }
            let len = prefix_len(&self.buf);
            if len > self.max {
                self.buf.clear();
                return Err(TooBig);
            }
            if self.buf.len() == PREFIX_LEN + len {
                let tag = u32::from_le_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]]);
                let payload = self.buf.split_off(PREFIX_LEN);
                self.buf.clear();
                out.push((tag, payload));
            }
        }
        Ok(out)
    }
}

fn prefix_len(b: &[u8]) -> usize {
    u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize
}

/// The connection and what waits on it.
struct Link {
    stream: Option<UnixStream>,
    /// Bytes not yet taken by the helper.
    out: VecDeque<u8>,
    inbox: Reassembler,
    /// The helper answered our Hello.
    ready: bool,
}

impl Default for Link {
    fn default() -> Link {
        Link {
            stream: None,
            out: VecDeque::new(),
            inbox: Reassembler::new(MAX_MESSAGE),
            ready: false,
        }
    }
}

/// What reached the surface, handed on once nothing is borrowed (a
/// callback may send frames straight back).
enum Event {
    Observed(bool),
    Invoke(pb::Invoke),
}

type Hook<T> = RefCell<Option<Rc<dyn Fn(T)>>>;

/// One surface's link to the helper (see the module docs).
pub struct InterimCarrier {
    tag: u32,
    surface: InterimSurface,
    path: Option<PathBuf>,
    link: RefCell<Link>,
    /// Bumped on every connection made, so watches of an old one stop.
    generation: Cell<u64>,
    /// A watch for "the socket takes more" is set up.
    write_watch: Cell<bool>,
    on_invoke: Hook<pb::Invoke>,
    on_observed: Hook<bool>,
    /// Called when bytes wait for the socket (the host then calls
    /// [`writable`](InterimCarrier::writable) once it takes more).
    on_blocked: RefCell<Option<Rc<dyn Fn()>>>,
}

impl InterimCarrier {
    /// The carrier of an app window's surface, at the session's socket.
    pub fn app(app_id: &str, tag: u32) -> InterimCarrier {
        InterimCarrier::at(socket_path(), InterimSurface::App(app_id.to_owned()), tag)
    }

    /// The carrier of a shell surface, at the session's socket.
    pub fn shell(surface: &str, tag: u32) -> InterimCarrier {
        InterimCarrier::at(
            socket_path(),
            InterimSurface::Shell(surface.to_owned()),
            tag,
        )
    }

    /// A carrier for the socket at `path` (None: there is none).
    pub fn at(path: Option<PathBuf>, surface: InterimSurface, tag: u32) -> InterimCarrier {
        InterimCarrier {
            tag,
            surface,
            path,
            link: RefCell::new(Link::default()),
            generation: Cell::new(0),
            write_watch: Cell::new(false),
            on_invoke: RefCell::new(None),
            on_observed: RefCell::new(None),
            on_blocked: RefCell::new(None),
        }
    }

    pub fn tag(&self) -> u32 {
        self.tag
    }

    /// Calls `f` when bytes wait for the socket to take more.
    pub fn set_blocked(&self, f: impl Fn() + 'static) {
        *self.on_blocked.borrow_mut() = Some(Rc::new(f));
    }

    /// Connects (if not connected) and says Hello. True when connected.
    pub fn connect(&self) -> bool {
        if self.is_connected() {
            return true;
        }
        let Some(path) = &self.path else {
            return false;
        };
        let Ok(stream) = UnixStream::connect(path) else {
            return false;
        };
        if stream.set_nonblocking(true).is_err() {
            return false;
        }
        let Some(hello) = message(self.tag, &self.hello()) else {
            return false;
        };
        {
            let mut l = self.link.borrow_mut();
            *l = Link {
                stream: Some(stream),
                ..Link::default()
            };
            l.out.extend(hello);
        }
        self.generation.set(self.generation.get() + 1);
        self.write_watch.set(false);
        self.flush_or_block();
        self.is_connected()
    }

    pub fn is_connected(&self) -> bool {
        self.link.borrow().stream.is_some()
    }

    /// Which connection this is (bumped on every one made).
    pub fn generation(&self) -> u64 {
        self.generation.get()
    }

    /// A second handle on the connection's socket, for watching it.
    pub fn stream_clone(&self) -> Option<UnixStream> {
        self.link.borrow().stream.as_ref()?.try_clone().ok()
    }

    /// Starts a watch for "the socket takes more"; false if one runs.
    pub fn begin_write_watch(&self) -> bool {
        !self.write_watch.replace(true)
    }

    /// Reads what the helper sent and hands it on. False once the
    /// connection has ended.
    pub fn readable(&self) -> bool {
        let mut events = Vec::new();
        let alive = self.read_in(&mut events);
        if !alive {
            self.close(&mut events);
        }
        self.dispatch(events);
        alive
    }

    /// Writes what waits. True while bytes still wait (keep watching).
    pub fn writable(&self) -> bool {
        let mut events = Vec::new();
        let more = match self.flush() {
            Ok(more) => more,
            Err(()) => {
                self.close(&mut events);
                false
            }
        };
        if !more {
            self.write_watch.set(false);
        }
        self.dispatch(events);
        more
    }

    /// Ends the connection (the surface is then not observed).
    pub fn disconnect(&self) {
        let mut events = Vec::new();
        self.close(&mut events);
        self.dispatch(events);
    }

    fn hello(&self) -> Vec<u8> {
        let name = match &self.surface {
            InterimSurface::App(id) => format!("app_id={id}"),
            InterimSurface::Shell(s) => format!("shell={s}"),
        };
        let features = FEATURES
            .iter()
            .map(|f| (*f).to_owned())
            .chain([name])
            .collect();
        encode_frame(1, 0, &Body::Hello(pb::Hello { features }))
    }

    /// Reads until the socket has nothing more; false when it ended or the
    /// helper broke a rule.
    fn read_in(&self, events: &mut Vec<Event>) -> bool {
        let mut l = self.link.borrow_mut();
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            let want = l.inbox.want().min(buf.len());
            let Some(stream) = l.stream.as_mut() else {
                return false;
            };
            let n = match stream.read(&mut buf[..want]) {
                Ok(0) => return false,
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => return true,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return false,
            };
            let Ok(messages) = l.inbox.push(&buf[..n]) else {
                return false;
            };
            for (tag, payload) in messages {
                if tag != self.tag || !take(&mut l, &payload, events) {
                    return false;
                }
            }
        }
    }

    /// Writes what it can. Ok(true) while bytes still wait.
    fn flush(&self) -> Result<bool, ()> {
        let mut l = self.link.borrow_mut();
        let Link { stream, out, .. } = &mut *l;
        let Some(stream) = stream.as_mut() else {
            return Ok(false);
        };
        while !out.is_empty() {
            let (head, _) = out.as_slices();
            match stream.write(head) {
                Ok(0) => return Err(()),
                Ok(n) => {
                    out.drain(..n);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(true),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => return Err(()),
            }
        }
        Ok(false)
    }

    /// Flushes; if bytes still wait, asks the host to watch the socket.
    fn flush_or_block(&self) {
        match self.flush() {
            Ok(true) => {
                let f = self.on_blocked.borrow().clone();
                if let Some(f) = f {
                    f();
                }
            }
            Ok(false) => {}
            Err(()) => self.disconnect(),
        }
    }

    fn close(&self, events: &mut Vec<Event>) {
        let mut l = self.link.borrow_mut();
        if let Some(s) = l.stream.take() {
            // The helper sees the end even while a watch holds a copy.
            let _ = s.shutdown(Shutdown::Both);
        }
        if std::mem::take(&mut l.ready) {
            events.push(Event::Observed(false));
        }
        *l = Link::default();
        self.write_watch.set(false);
    }

    fn dispatch(&self, events: Vec<Event>) {
        for e in events {
            match e {
                Event::Observed(on) => {
                    let f = self.on_observed.borrow().clone();
                    if let Some(f) = f {
                        f(on);
                    }
                }
                Event::Invoke(inv) => {
                    let f = self.on_invoke.borrow().clone();
                    if let Some(f) = f {
                        f(inv);
                    }
                }
            }
        }
    }
}

/// One message from the helper: its Hello (observed; again: send
/// everything again), or an invoke once it has said hello. False for
/// anything else: the connection is dropped.
fn take(l: &mut Link, payload: &[u8], events: &mut Vec<Event>) -> bool {
    if payload.starts_with(&MAGIC) {
        let hello = decode_frame(payload, MAX_PART_BYTES).ok().filter(|f| {
            payload.len() == HEADER_LEN + f.header.body_len as usize
                && matches!(f.body, Body::Hello(_))
        });
        if hello.is_none() {
            return false;
        }
        if l.ready {
            events.push(Event::Observed(false));
        }
        l.ready = true;
        events.push(Event::Observed(true));
        return true;
    }
    if !l.ready {
        return false;
    }
    match pb::Invoke::decode(payload) {
        Ok(inv) => {
            events.push(Event::Invoke(inv));
            true
        }
        Err(_) => false,
    }
}

/// `$XDG_RUNTIME_DIR/pikko/pap/interim.sock`, when the folder is an
/// absolute path.
pub fn socket_path() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(SOCKET))
}

impl Carrier for InterimCarrier {
    /// Sends one frame once the helper has said hello; before that it is
    /// dropped (the pages snapshot when they become observed).
    fn send(&self, frame: Vec<u8>) {
        let too_much = {
            let mut l = self.link.borrow_mut();
            if !l.ready {
                return;
            }
            let Some(m) = message(self.tag, &frame) else {
                // No surface frame is this big (the surface checks).
                return;
            };
            l.out.extend(m);
            l.out.len() > MAX_QUEUED
        };
        if too_much {
            eprintln!("pap: the helper isn't taking this surface's frames; reconnecting later");
            self.disconnect();
            return;
        }
        self.flush_or_block();
    }

    fn on_invoke(&self, f: Box<dyn Fn(pb::Invoke)>) {
        *self.on_invoke.borrow_mut() = Some(Rc::from(f));
    }

    fn on_observed(&self, f: Box<dyn Fn(bool)>) {
        *self.on_observed.borrow_mut() = Some(Rc::from(f));
    }
}

impl Drop for InterimCarrier {
    fn drop(&mut self) {
        if let Some(s) = self.link.get_mut().stream.take() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::time::{Duration, Instant};

    use pap_schema::{FrameKind, decode_frame};

    use super::*;

    fn listener(name: &str) -> (PathBuf, UnixListener) {
        let dir = std::env::temp_dir().join(format!("papc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("i.sock");
        let l = UnixListener::bind(&path).unwrap();
        (path, l)
    }

    /// Reads one message (blocking, with a timeout).
    fn read_message(s: &mut UnixStream) -> Option<(u32, Vec<u8>)> {
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut prefix = [0u8; PREFIX_LEN];
        s.read_exact(&mut prefix).ok()?;
        let tag = u32::from_le_bytes(prefix[..4].try_into().unwrap());
        let len = u32::from_le_bytes(prefix[4..].try_into().unwrap()) as usize;
        let mut body = vec![0; len];
        s.read_exact(&mut body).ok()?;
        Some((tag, body))
    }

    fn helper_hello() -> Vec<u8> {
        encode_frame(
            1,
            0,
            &Body::Hello(pb::Hello {
                features: vec!["snapshot_parts".into()],
            }),
        )
    }

    /// Calls `readable` until `done` holds (the socket is non-blocking).
    fn pump(c: &InterimCarrier, done: impl Fn() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end {
            if !c.readable() {
                return done();
            }
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        done()
    }

    struct Seen {
        observed: Rc<RefCell<Vec<bool>>>,
        invokes: Rc<RefCell<Vec<u64>>>,
    }

    fn watch(c: &InterimCarrier) -> Seen {
        let observed: Rc<RefCell<Vec<bool>>> = Rc::default();
        let invokes: Rc<RefCell<Vec<u64>>> = Rc::default();
        let o = observed.clone();
        c.on_observed(Box::new(move |b| o.borrow_mut().push(b)));
        let i = invokes.clone();
        c.on_invoke(Box::new(move |inv| i.borrow_mut().push(inv.request_id)));
        Seen { observed, invokes }
    }

    #[test]
    fn hello_first_then_frames_tagged_and_invokes_back() {
        let (path, l) = listener("flow");
        let c = InterimCarrier::at(
            Some(path),
            InterimSurface::App("org.pikkoos.Notes".into()),
            9,
        );
        let seen = watch(&c);
        // Before the helper's hello nothing goes out.
        c.send(encode_frame(5, 4, &Body::Settle(pb::Settle { busy: true })));
        assert!(c.connect());
        let (mut h, _) = l.accept().unwrap();
        let (tag, first) = read_message(&mut h).unwrap();
        assert_eq!(tag, 9);
        let f = decode_frame(&first, MAX_PART_BYTES).unwrap();
        assert_eq!(f.header.kind, FrameKind::Hello as u16);
        let Body::Hello(hello) = f.body else { panic!() };
        assert!(
            hello
                .features
                .contains(&"app_id=org.pikkoos.Notes".to_string())
        );
        assert!(hello.features.contains(&"text_delta".to_string()));
        assert!(
            seen.observed.borrow().is_empty(),
            "not observed before the helper answers"
        );
        c.send(encode_frame(
            6,
            5,
            &Body::Settle(pb::Settle { busy: false }),
        ));

        // The helper's hello: observed; then frames go, tagged.
        h.write_all(&message(9, &helper_hello()).unwrap()).unwrap();
        assert!(pump(&c, || *seen.observed.borrow() == vec![true]));
        let frame = encode_frame(7, 0, &Body::Settle(pb::Settle { busy: true }));
        c.send(frame.clone());
        let (tag, got) = read_message(&mut h).unwrap();
        assert_eq!(
            (tag, got),
            (9, frame),
            "only frames after the hello, the earlier ones dropped"
        );

        // Invokes come back, split across reads.
        let inv = |id| {
            message(
                9,
                &pb::Invoke {
                    request_id: id,
                    action: 1,
                    ..Default::default()
                }
                .encode_to_vec(),
            )
            .unwrap()
        };
        let mut both = inv(7);
        both.extend(inv(8));
        for chunk in both.chunks(3) {
            h.write_all(chunk).unwrap();
            h.flush().unwrap();
            std::thread::sleep(Duration::from_millis(1));
            c.readable();
        }
        assert!(pump(&c, || *seen.invokes.borrow() == vec![7, 8]));

        // A second hello asks for everything again: observed off and on.
        h.write_all(&message(9, &helper_hello()).unwrap()).unwrap();
        assert!(pump(&c, || *seen.observed.borrow() == vec![true, false, true]));

        // The helper goes: not observed, and not connected.
        drop(h);
        assert!(pump(&c, || !c.is_connected()));
        assert_eq!(*seen.observed.borrow(), vec![true, false, true, false]);
    }

    #[test]
    fn a_rule_broken_by_the_helper_ends_the_connection() {
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("another tag", message(3, &helper_hello()).unwrap()),
            (
                "an invoke before hello",
                message(9, &pb::Invoke::default().encode_to_vec()).unwrap(),
            ),
            ("a length over the limit", {
                let mut m = 9u32.to_le_bytes().to_vec();
                m.extend((MAX_MESSAGE as u32 + 1).to_le_bytes());
                m
            }),
            (
                "a frame that isn't hello",
                message(
                    9,
                    &encode_frame(1, 0, &Body::Settle(pb::Settle { busy: true })),
                )
                .unwrap(),
            ),
        ];
        for (why, bytes) in cases {
            let (path, l) = listener("rule");
            let c = InterimCarrier::at(Some(path), InterimSurface::Shell("dock".into()), 9);
            let seen = watch(&c);
            assert!(c.connect());
            let (mut h, _) = l.accept().unwrap();
            let (_, hello) = read_message(&mut h).unwrap();
            let Body::Hello(hello) = decode_frame(&hello, MAX_PART_BYTES).unwrap().body else {
                panic!()
            };
            assert!(hello.features.contains(&"shell=dock".to_string()));
            h.write_all(&bytes).unwrap();
            assert!(pump(&c, || !c.is_connected()), "{why}");
            assert!(seen.invokes.borrow().is_empty(), "{why}");
            // The helper sees the end.
            let mut b = [0u8; 1];
            assert_eq!(h.read(&mut b).unwrap(), 0, "{why}");
        }
    }

    #[test]
    fn no_socket_means_no_connection_and_dropping_closes() {
        let c = InterimCarrier::at(None, InterimSurface::App("org.pikkoos.Notes".into()), 1);
        assert!(!c.connect());
        let (path, l) = listener("drop");
        let missing = path.with_file_name("none.sock");
        let c = InterimCarrier::at(
            Some(missing),
            InterimSurface::App("org.pikkoos.Notes".into()),
            1,
        );
        assert!(!c.connect());

        let c = InterimCarrier::at(
            Some(path),
            InterimSurface::App("org.pikkoos.Notes".into()),
            1,
        );
        assert!(c.connect());
        let generation = c.generation();
        let (mut h, _) = l.accept().unwrap();
        read_message(&mut h).unwrap();
        // A watch holding a copy of the socket doesn't keep it open.
        let copy = c.stream_clone().unwrap();
        drop(c);
        let mut b = [0u8; 1];
        h.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        assert_eq!(h.read(&mut b).unwrap(), 0, "the helper sees the end");
        drop(copy);
        assert!(generation >= 1);
    }

    #[test]
    fn a_helper_that_stops_reading_is_dropped_not_waited_for() {
        let (path, l) = listener("stuck");
        let c = InterimCarrier::at(
            Some(path),
            InterimSurface::App("org.pikkoos.Notes".into()),
            2,
        );
        let seen = watch(&c);
        let blocked = Rc::new(Cell::new(0));
        let b = blocked.clone();
        c.set_blocked(move || b.set(b.get() + 1));
        assert!(c.connect());
        let (mut h, _) = l.accept().unwrap();
        read_message(&mut h).unwrap();
        h.write_all(&message(2, &helper_hello()).unwrap()).unwrap();
        assert!(pump(&c, || *seen.observed.borrow() == vec![true]));
        // The helper never reads again: sends never block, and past the cap
        // the connection goes.
        let big = encode_frame(
            1,
            0,
            &Body::Hello(pb::Hello {
                features: vec!["x".repeat(60_000)],
            }),
        );
        let start = Instant::now();
        for _ in 0..(MAX_QUEUED / big.len() + 8) {
            c.send(big.clone());
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(blocked.get() > 0, "the host was asked to watch for room");
        assert!(!c.is_connected());
        assert_eq!(*seen.observed.borrow(), vec![true, false]);
    }

    #[test]
    fn reassembler_takes_any_split_and_caps_the_length() {
        let a = message(4, b"one").unwrap();
        let b = message(4, &[7u8; 300]).unwrap();
        let both: Vec<u8> = a.iter().chain(b.iter()).copied().collect();
        for chunk in [1, 2, 9, both.len()] {
            let mut r = Reassembler::new(MAX_MESSAGE);
            let mut got = Vec::new();
            for p in both.chunks(chunk) {
                got.extend(r.push(p).unwrap());
            }
            assert_eq!(got, vec![(4, b"one".to_vec()), (4, vec![7u8; 300])]);
        }
        let mut r = Reassembler::new(10);
        let mut big = 1u32.to_le_bytes().to_vec();
        big.extend(11u32.to_le_bytes());
        assert!(r.push(&big).is_err());
        assert_eq!(r.buffered(), 0);
    }
}
