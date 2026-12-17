//! The clipboard watcher (design 9.2.8): the selection through
//! `ext_data_control_manager_v1`, or `zwlr_data_control_manager_v1` where
//! the compositor has only that. Both are privileged: labwc offers them on
//! its real socket only, never to apps.
//!
//! Each new selection is checked with [`History::wants`] before anything is
//! read: nothing a password manager marks secret
//! (`x-kde-passwordManagerHint`) and only the one type the history keeps.
//! The worker asks for it (`receive`) and a short-lived thread reads the
//! pipe, at most [`READ_TIMEOUT`] and one byte over the limit, so a slow
//! or hung app never holds up the worker (windows, outputs, Night light and
//! every command go on meanwhile). At most two reads run at once; a newer
//! selection waits in place of the one waiting before. The bytes come back
//! to the worker, which hands them to [`History::offer`]; a read that ends
//! after a newer selection's was used, or after an item was copied back
//! from the command bar, is dropped (`clip::Reads`). The history lives here, on the worker's
//! thread; the main loop gets a copy of the list (`WlEvent::Clip`, the
//! contents shared, not copied) after each change and sends back
//! `ClipPin`, `ClipCopy` and `CopyText`.
//!
//! Putting something on the clipboard (`ClipCopy`, `CopyText`) makes the
//! worker the selection's source: it hands the bytes to whoever pastes, on
//! a thread of their own within 2 s, at most four at once
//! (`clip::Pastes`), until another selection replaces it. Its own selection
//! is never read back.
//!
//! Nothing here logs, sends or stores clipboard contents (pinned text is
//! saved by the history, to a file only the user can read).

use std::collections::HashMap;
use std::io::{self, PipeReader, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use pikko_shell_core::clip::{
    self, ClipId, Content, History, MAX_PASTES, PASTE_DEADLINE, Pastes, Reads, Selection,
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use wayland_client::backend::ObjectId;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self, ExtDataControlDeviceV1},
    ext_data_control_manager_v1::{self, ExtDataControlManagerV1},
    ext_data_control_offer_v1::{self, ExtDataControlOfferV1},
    ext_data_control_source_v1::{self, ExtDataControlSourceV1},
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::{self, ZwlrDataControlManagerV1},
    zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
    zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
};

use super::{State, WlEvent};

/// How long one selection may take to be read before it is skipped.
const READ_TIMEOUT: Duration = Duration::from_millis(500);

/// [`READ_TIMEOUT`]; with test hooks, `PIKKO_CLIP_READ_TIMEOUT_MS` (100 to
/// 10000) when set, so the rig can hold a read open long enough to see
/// whether anything else waits for it.
fn read_timeout() -> Duration {
    #[cfg(feature = "test-hooks")]
    if let Some(ms) = std::env::var("PIKKO_CLIP_READ_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|ms| (100..=10_000).contains(ms))
    {
        return Duration::from_millis(ms);
    }
    READ_TIMEOUT
}
/// The most types one offer may list (more are ignored).
const MAX_MIMES: usize = 64;

/// One of the two protocols' objects, so the rest is written once.
enum Manager {
    Ext(ExtDataControlManagerV1),
    Wlr(ZwlrDataControlManagerV1),
}

enum Device {
    Ext(ExtDataControlDeviceV1),
    Wlr(ZwlrDataControlDeviceV1),
}

enum Offer {
    Ext(ExtDataControlOfferV1),
    Wlr(ZwlrDataControlOfferV1),
}

enum Source {
    Ext(ExtDataControlSourceV1),
    Wlr(ZwlrDataControlSourceV1),
}

impl Manager {
    fn source(&self, qh: &QueueHandle<State>) -> Source {
        match self {
            Manager::Ext(m) => Source::Ext(m.create_data_source(qh, ())),
            Manager::Wlr(m) => Source::Wlr(m.create_data_source(qh, ())),
        }
    }

    fn device(&self, seat: &WlSeat, qh: &QueueHandle<State>) -> Device {
        match self {
            Manager::Ext(m) => Device::Ext(m.get_data_device(seat, qh, ())),
            Manager::Wlr(m) => Device::Wlr(m.get_data_device(seat, qh, ())),
        }
    }
}

impl Device {
    fn set_selection(&self, source: &Source) {
        match (self, source) {
            (Device::Ext(d), Source::Ext(s)) => d.set_selection(Some(s)),
            (Device::Wlr(d), Source::Wlr(s)) => d.set_selection(Some(s)),
            // Made by the same manager: never mixed.
            _ => {}
        }
    }

    fn destroy(&self) {
        match self {
            Device::Ext(d) => d.destroy(),
            Device::Wlr(d) => d.destroy(),
        }
    }
}

impl Offer {
    fn id(&self) -> ObjectId {
        match self {
            Offer::Ext(o) => o.id(),
            Offer::Wlr(o) => o.id(),
        }
    }

    fn receive(&self, mime: &str, fd: BorrowedFd<'_>) {
        match self {
            Offer::Ext(o) => o.receive(mime.to_owned(), fd),
            Offer::Wlr(o) => o.receive(mime.to_owned(), fd),
        }
    }

    fn destroy(&self) {
        match self {
            Offer::Ext(o) => o.destroy(),
            Offer::Wlr(o) => o.destroy(),
        }
    }
}

impl Source {
    fn id(&self) -> ObjectId {
        match self {
            Source::Ext(s) => s.id(),
            Source::Wlr(s) => s.id(),
        }
    }

    fn offer(&self, mime: &str) {
        match self {
            Source::Ext(s) => s.offer(mime.to_owned()),
            Source::Wlr(s) => s.offer(mime.to_owned()),
        }
    }
}

/// The worker's clipboard: the history, the data device, and the
/// selection the shell set itself while it is the selection.
#[derive(Default)]
pub struct Clipboard {
    /// Where pinned text is saved (`None`: nowhere).
    pins: Option<PathBuf>,
    history: Option<History>,
    manager: Option<Manager>,
    device: Option<Device>,
    qh: Option<QueueHandle<State>>,
    /// The types each offer announced so far, by offer.
    offers: HashMap<ObjectId, Vec<String>>,
    own: Option<(ObjectId, Arc<Content>)>,
    /// Reads finish here: their results, and a socket pair whose read end
    /// the worker polls (a byte per result).
    reads: Option<Finishing>,
    /// The reads under way (at most two, the newest waiting), newest wins.
    queue: Reads<Pending>,
    /// The pastes of the shell's selection being written now.
    pastes: Pastes,
}

/// A selection to read: its offer, the types it announced, the one read.
struct Pending {
    offer: Offer,
    mimes: Vec<String>,
    mime: &'static str,
}

/// One finished read of selection `seq`.
struct ReadDone {
    seq: u64,
    mimes: Vec<String>,
    mime: &'static str,
    bytes: Option<Vec<u8>>,
}

struct Finishing {
    tx: mpsc::Sender<ReadDone>,
    rx: mpsc::Receiver<ReadDone>,
    wake_rx: UnixStream,
    wake_tx: Arc<UnixStream>,
}

impl Clipboard {
    /// The clipboard, saving pins at `pins`. Without a socket pair for the
    /// reads (logged) there is no history.
    pub fn new(pins: Option<PathBuf>) -> Clipboard {
        let reads = UnixStream::pair()
            .and_then(|(a, b)| {
                a.set_nonblocking(true)?;
                b.set_nonblocking(true)?;
                Ok((a, b))
            })
            .map_err(|e| eprintln!("pikko-shell: no clipboard history: {e}"))
            .ok()
            .map(|(wake_rx, wake_tx)| {
                let (tx, rx) = mpsc::channel();
                Finishing {
                    tx,
                    rx,
                    wake_rx,
                    wake_tx: Arc::new(wake_tx),
                }
            });
        Clipboard {
            pins,
            reads,
            ..Clipboard::default()
        }
    }

    /// What the worker polls for finished reads.
    pub fn wake_fd(&self) -> Option<BorrowedFd<'_>> {
        self.reads.as_ref().map(|r| r.wake_rx.as_fd())
    }
}

/// Binds data control (ext first, else wlr) and starts watching the
/// selection. Without either, or without a seat, there is no clipboard
/// history (logged); the main loop never hears of one.
pub fn bind(state: &mut State, globals: &GlobalList, qh: &QueueHandle<State>) {
    let manager = match globals.bind::<ExtDataControlManagerV1, _, _>(qh, 1..=1, ()) {
        Ok(m) => Manager::Ext(m),
        Err(_) => match globals.bind::<ZwlrDataControlManagerV1, _, _>(qh, 1..=1, ()) {
            Ok(m) => Manager::Wlr(m),
            Err(_) => {
                eprintln!(
                    "pikko-shell: the compositor offers no data control; there is no clipboard history"
                );
                return;
            }
        },
    };
    let Some(seat) = state.seat.clone() else {
        eprintln!("pikko-shell: no seat; there is no clipboard history");
        return;
    };
    if state.clip.reads.is_none() {
        return;
    }
    let device = manager.device(&seat, qh);
    let history = match &state.clip.pins {
        Some(path) => History::load(path),
        None => History::in_memory(),
    };
    let items = history.items().to_vec();
    state.clip.history = Some(history);
    state.clip.manager = Some(manager);
    state.clip.device = Some(device);
    state.clip.qh = Some(qh.clone());
    state.emit(WlEvent::Clip(items));
}

/// Pins or unpins an item (the history saves pinned text).
pub fn pin(state: &mut State, id: ClipId, on: bool) {
    let Some(history) = state.clip.history.as_mut() else {
        return;
    };
    if let Err(e) = history.pin(id, on) {
        // Words only: never the item.
        eprintln!("pikko-shell: clipboard pin: {}", e.words());
    }
    let items = history.items().to_vec();
    state.emit(WlEvent::Clip(items));
}

/// Puts item `id` back on the clipboard (and at the top of the history).
pub fn copy_item(state: &mut State, id: ClipId) {
    let Some(content) = state.clip.history.as_mut().and_then(|h| h.promote(id)) else {
        return;
    };
    set_selection(state, content);
    if let Some(h) = &state.clip.history {
        let items = h.items().to_vec();
        state.emit(WlEvent::Clip(items));
    }
}

/// Puts `text` on the clipboard (a snippet). It isn't added to the history.
pub fn copy_text(state: &mut State, text: String) {
    set_selection(state, Arc::new(Content::Text(text)));
}

fn set_selection(state: &mut State, content: Arc<Content>) {
    let c = &mut state.clip;
    let (Some(manager), Some(device), Some(qh)) = (&c.manager, &c.device, &c.qh) else {
        return;
    };
    let source = manager.source(qh);
    for mime in content.mimes() {
        source.offer(mime);
    }
    device.set_selection(&source);
    // The one it replaces (if it was the shell's) is cancelled and
    // destroyed when the compositor says so.
    c.own = Some((source.id(), content));
    // The newest of all: no read started before it lands above it, and the
    // selection waiting to be read is not read.
    if let Some(p) = c.queue.copied() {
        p.offer.destroy();
    }
}

/// A new selection: unless it is the shell's own, or the history wants
/// nothing of it (a password manager's secret, no type it keeps), its one
/// type is asked for and read on a thread of its own: at most two at once,
/// a newer one waiting (in place of the one waiting before).
fn selection(state: &mut State, conn: &Connection, offer: Option<Offer>) {
    let Some(offer) = offer else { return };
    let mimes = state.clip.offers.remove(&offer.id()).unwrap_or_default();
    let mime = match (&state.clip.history, &state.clip.own) {
        (Some(history), None) => history.wants(&mimes),
        _ => None,
    };
    let (Some(mime), true) = (mime, state.clip.reads.is_some()) else {
        offer.destroy();
        return;
    };
    match state.clip.queue.selection(Pending { offer, mimes, mime }) {
        Selection::Start(seq, p) => start_read(state, conn, seq, p),
        Selection::Wait { dropped } => {
            if let Some(p) = dropped {
                p.offer.destroy();
            }
        }
    }
}

/// Asks for selection `p` and reads it on a thread of its own, as read
/// number `seq`; its result comes back through `reads_done`.
fn start_read(state: &mut State, conn: &Connection, seq: u64, p: Pending) {
    let Pending { offer, mimes, mime } = p;
    let Some(reads) = &state.clip.reads else {
        offer.destroy();
        return;
    };
    let tx = reads.tx.clone();
    let wake = reads.wake_tx.clone();
    let pipe = io::pipe();
    if let Ok((_, writer)) = &pipe {
        // The request carries its own copy of the write end (the
        // connection duplicates it): ours closes below, so the pipe ends
        // when the app's does.
        offer.receive(mime, writer.as_fd());
    }
    offer.destroy();
    // Sent now rather than at the next turn of the loop (a full socket is
    // flushed by the loop later).
    let _ = conn.flush();
    let reader = pipe.ok().map(|(reader, _writer)| reader);
    let timeout = read_timeout();
    let finish = move |bytes: Option<Vec<u8>>| {
        if tx
            .send(ReadDone {
                seq,
                mimes,
                mime,
                bytes,
            })
            .is_ok()
        {
            // Non-blocking: a full buffer already holds a wake-up.
            let _ = (&*wake).write(&[1]);
        }
    };
    let Some(reader) = reader else {
        // No pipe: this read ends at once, empty (its slot comes back).
        finish(None);
        return;
    };
    let finish_here = finish.clone();
    let started = std::thread::Builder::new()
        .name("pikko-clip-read".into())
        .spawn(move || finish(read_pipe(reader, clip::read_cap(mime), timeout)));
    if let Err(e) = started {
        eprintln!("pikko-shell: clipboard not read: {e}");
        finish_here(None);
    }
}

/// Reads that finished: each goes to the history unless a newer selection's
/// read (or a copy from the bar) came first; a waiting selection starts.
pub fn reads_done(state: &mut State, conn: &Connection) {
    let Some(reads) = &mut state.clip.reads else {
        return;
    };
    let mut buf = [0u8; 64];
    while matches!((&reads.wake_rx).read(&mut buf), Ok(n) if n > 0) {}
    let done: Vec<ReadDone> = reads.rx.try_iter().collect();
    let mut changed = false;
    for d in done {
        let finished = state.clip.queue.finished(d.seq);
        if finished.use_it
            && let (Some(history), Some(bytes)) = (state.clip.history.as_mut(), d.bytes)
        {
            let mime = d.mime;
            changed |= history.offer(&d.mimes, move |m| (m == mime).then_some(bytes));
        }
        if let Some((seq, p)) = finished.next {
            start_read(state, conn, seq, p);
        }
    }
    if changed && let Some(h) = &state.clip.history {
        let items = h.items().to_vec();
        state.emit(WlEvent::Clip(items));
    }
}

/// Reads a selection's pipe: at most `cap` bytes, within `timeout`. `None`
/// when it couldn't be read in time (a slow or hung app).
fn read_pipe(mut reader: PipeReader, cap: usize, timeout: Duration) -> Option<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut out = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        let wait = Timespec::try_from(left).ok()?;
        let mut fds = [PollFd::new(&reader, PollFlags::IN)];
        match poll(&mut fds, Some(&wait)) {
            Ok(0) => return None,
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => return None,
        }
        match reader.read(&mut buf) {
            Ok(0) => return Some(out),
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if out.len() >= cap {
                    out.truncate(cap);
                    return Some(out);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

/// Someone pastes the shell's selection: its bytes go to `fd` on a thread
/// of their own, within [`PASTE_DEADLINE`] (a reader that doesn't read
/// gives up the thread then), at most [`MAX_PASTES`] at once (more get
/// their pipe closed at once: an empty paste).
fn send(state: &State, source: &ObjectId, mime: &str, fd: OwnedFd) {
    let Some((id, content)) = &state.clip.own else {
        return;
    };
    if id != source {
        return;
    }
    let _ = state
        .clip
        .pastes
        .start(fd, content.clone(), mime, PASTE_DEADLINE, MAX_PASTES);
}

/// A source of the shell's was replaced: forgotten.
fn cancelled(state: &mut State, source: &ObjectId) {
    if state.clip.own.as_ref().is_some_and(|(id, _)| id == source) {
        state.clip.own = None;
    }
}

/// The device ended (the seat went away): no more clipboard events.
fn finished(state: &mut State) {
    if let Some(d) = state.clip.device.take() {
        d.destroy();
    }
    state.clip.offers.clear();
    state.clip.own = None;
}

fn offered(state: &mut State, offer: &ObjectId, mime: String) {
    if let Some(list) = state.clip.offers.get_mut(offer)
        && list.len() < MAX_MIMES
    {
        list.push(mime);
    }
}

/// The same handling for both protocols' devices, offers and sources.
macro_rules! data_control {
    ($variant:ident, $manager:ty, $manager_mod:ident, $device:ty, $device_mod:ident,
     $offer:ty, $offer_mod:ident, $source:ty, $source_mod:ident) => {
        impl Dispatch<$manager, ()> for State {
            fn event(
                _: &mut Self,
                _: &$manager,
                _: $manager_mod::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }

        impl Dispatch<$device, ()> for State {
            fn event(
                state: &mut Self,
                _: &$device,
                event: $device_mod::Event,
                _: &(),
                conn: &Connection,
                _: &QueueHandle<Self>,
            ) {
                match event {
                    $device_mod::Event::DataOffer { id } => {
                        state.clip.offers.insert(id.id(), Vec::new());
                    }
                    $device_mod::Event::Selection { id } => {
                        selection(state, conn, id.map(Offer::$variant));
                    }
                    // The primary selection (middle-click paste) isn't kept.
                    $device_mod::Event::PrimarySelection { id: Some(offer) } => {
                        state.clip.offers.remove(&offer.id());
                        offer.destroy();
                    }
                    $device_mod::Event::Finished => finished(state),
                    _ => {}
                }
            }

            event_created_child!(State, $device, [
                $device_mod::EVT_DATA_OFFER_OPCODE => ($offer, ()),
            ]);
        }

        impl Dispatch<$offer, ()> for State {
            fn event(
                state: &mut Self,
                offer: &$offer,
                event: $offer_mod::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                if let $offer_mod::Event::Offer { mime_type } = event {
                    offered(state, &offer.id(), mime_type);
                }
            }
        }

        impl Dispatch<$source, ()> for State {
            fn event(
                state: &mut Self,
                source: &$source,
                event: $source_mod::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                match event {
                    $source_mod::Event::Send { mime_type, fd } => {
                        send(state, &source.id(), &mime_type, fd);
                    }
                    $source_mod::Event::Cancelled => {
                        cancelled(state, &source.id());
                        source.destroy();
                    }
                    _ => {}
                }
            }
        }
    };
}

data_control!(
    Ext,
    ExtDataControlManagerV1,
    ext_data_control_manager_v1,
    ExtDataControlDeviceV1,
    ext_data_control_device_v1,
    ExtDataControlOfferV1,
    ext_data_control_offer_v1,
    ExtDataControlSourceV1,
    ext_data_control_source_v1
);
data_control!(
    Wlr,
    ZwlrDataControlManagerV1,
    zwlr_data_control_manager_v1,
    ZwlrDataControlDeviceV1,
    zwlr_data_control_device_v1,
    ZwlrDataControlOfferV1,
    zwlr_data_control_offer_v1,
    ZwlrDataControlSourceV1,
    zwlr_data_control_source_v1
);
