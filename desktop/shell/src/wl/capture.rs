//! Print's capture (design 9.2.13): one output's picture through
//! `zwlr_screencopy_manager_v1`, which labwc offers only on its real
//! (trusted) socket, as a PNG.
//!
//! Each capture opens a short Wayland connection of its own to the shell's
//! display and closes it after; it blocks, so it runs off the main loop
//! (`gio::spawn_blocking`). The pixels go into a memfd the compositor
//! copies into, then into a PNG (GDK's encoder; its textures may be used
//! from any thread). Nothing is written to disk here and nothing leaves
//! the shell: the caller saves the PNG (`pikko_shell_core::screenshot`).

use std::fmt;
use std::fs::File;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use gtk4::prelude::*;
use gtk4::{gdk, glib};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer, wl_output, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

use pikko_shell_core::screenshot::picture_rect;

use super::socket_path;

/// How long the compositor may take to answer.
const DEADLINE: Duration = Duration::from_secs(5);
/// The largest picture taken (a 16K screen).
const MAX_SIDE: u32 = 16_384;
/// The largest buffer, in bytes.
const MAX_BYTES: u64 = 1 << 30;

/// Why there is no screenshot.
#[derive(Debug)]
pub enum CaptureError {
    /// No display to connect to, or no connection.
    Connect(String),
    /// The compositor offers no screencopy (the apps' socket hides it).
    NoScreencopy,
    /// No such output (or none at all).
    NoOutput,
    /// The compositor offered no buffer format Pikko reads.
    Format,
    /// The compositor said the copy failed, or never answered.
    Failed(String),
    /// The pixels couldn't be made a PNG.
    Encode,
    /// The chosen area holds nothing (empty, or off the screen).
    Nothing,
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CaptureError::Connect(e) => write!(f, "no Wayland connection: {e}"),
            CaptureError::NoScreencopy => write!(f, "the compositor offers no screencopy"),
            CaptureError::NoOutput => write!(f, "no such screen"),
            CaptureError::Format => write!(f, "no buffer format Plutos can read"),
            CaptureError::Failed(e) => write!(f, "the copy failed: {e}"),
            CaptureError::Encode => write!(f, "the picture couldn't be encoded"),
            CaptureError::Nothing => write!(f, "nothing in the chosen area"),
        }
    }
}

/// What the compositor said about the frame.
#[derive(Default)]
struct Frame {
    /// (format, width, height, stride) for each shm buffer type offered.
    shm: Vec<(wl_shm::Format, u32, u32, u32)>,
    /// All buffer types are listed (version 3), or the first came (older).
    described: bool,
    y_invert: bool,
    ready: bool,
    failed: bool,
}

#[derive(Default)]
struct State {
    names: Vec<(wl_output::WlOutput, String)>,
    frame: Frame,
    frame_version: u32,
}

/// The output named `output` (the shell asks for the main output; the
/// first one listed when `None`), as a PNG. Blocks for up to a few seconds.
pub fn screenshot(output: Option<&str>) -> Result<Vec<u8>, CaptureError> {
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    let path = socket_path(&display).map_err(|e| CaptureError::Connect(e.to_string()))?;
    let stream = UnixStream::connect(&path).map_err(|e| CaptureError::Connect(e.to_string()))?;
    let conn = Connection::from_socket(stream).map_err(|e| CaptureError::Connect(e.to_string()))?;
    let (globals, mut queue): (_, EventQueue<State>) =
        registry_queue_init(&conn).map_err(|e| CaptureError::Connect(e.to_string()))?;
    let qh = queue.handle();
    let mut state = State::default();

    let manager: ZwlrScreencopyManagerV1 = globals
        .bind(&qh, 1..=3, ())
        .map_err(|_| CaptureError::NoScreencopy)?;
    let shm: wl_shm::WlShm = globals
        .bind(&qh, 1..=1, ())
        .map_err(|e| CaptureError::Connect(e.to_string()))?;
    let outputs: Vec<(u32, u32)> = globals.contents().with_list(|list| {
        list.iter()
            .filter(|g| g.interface == wl_output::WlOutput::interface().name)
            .map(|g| (g.name, g.version))
            .collect()
    });
    let mut bound = Vec::new();
    for (name, version) in outputs {
        let o: wl_output::WlOutput = globals.registry().bind(name, version.min(4), &qh, ());
        bound.push(o);
    }
    queue
        .roundtrip(&mut state)
        .map_err(|e| CaptureError::Connect(e.to_string()))?;
    let target = match output {
        Some(want) => state
            .names
            .iter()
            .find(|(_, n)| n == want)
            .map(|(o, _)| o.clone()),
        None => bound.first().cloned(),
    }
    .ok_or(CaptureError::NoOutput)?;

    state.frame_version = manager.version();
    let frame = manager.capture_output(0, &target, &qh, ());
    let deadline = Instant::now() + DEADLINE;
    dispatch_until(&conn, &mut queue, &mut state, deadline, |s| {
        s.frame.described || s.frame.failed
    })?;
    if state.frame.failed {
        frame.destroy();
        return Err(CaptureError::Failed("refused".into()));
    }
    let (format, width, height, stride, memory) = state
        .frame
        .shm
        .iter()
        .find_map(|&(f, w, h, s)| memory_format(f).map(|m| (f, w, h, s, m)))
        .ok_or(CaptureError::Format)?;
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE || stride < width * 4 {
        frame.destroy();
        return Err(CaptureError::Format);
    }
    let size = u64::from(stride) * u64::from(height);
    if size > MAX_BYTES {
        frame.destroy();
        return Err(CaptureError::Format);
    }
    let fd = memfd_create("pikko-screenshot", MemfdFlags::CLOEXEC)
        .map_err(|e| CaptureError::Failed(e.to_string()))?;
    let file = File::from(fd);
    file.set_len(size)
        .map_err(|e| CaptureError::Failed(e.to_string()))?;
    let pool = shm.create_pool(file.as_fd(), size as i32, &qh, ());
    let buffer = pool.create_buffer(
        0,
        width as i32,
        height as i32,
        stride as i32,
        format,
        &qh,
        (),
    );
    frame.copy(&buffer);
    let done = dispatch_until(&conn, &mut queue, &mut state, deadline, |s| {
        s.frame.ready || s.frame.failed
    });
    frame.destroy();
    buffer.destroy();
    pool.destroy();
    let _ = conn.flush();
    done?;
    if !state.frame.ready {
        return Err(CaptureError::Failed("not copied".into()));
    }

    let mut pixels = vec![0u8; size as usize];
    file.read_exact_at(&mut pixels, 0)
        .map_err(|e| CaptureError::Failed(e.to_string()))?;
    if state.frame.y_invert {
        let row = stride as usize;
        let mut flipped = Vec::with_capacity(pixels.len());
        for r in pixels.chunks_exact(row).rev() {
            flipped.extend_from_slice(r);
        }
        pixels = flipped;
    }
    let texture = gdk::MemoryTexture::new(
        width as i32,
        height as i32,
        memory,
        &glib::Bytes::from_owned(pixels),
        stride as usize,
    );
    let png = texture.save_to_png_bytes();
    if png.is_empty() {
        return Err(CaptureError::Encode);
    }
    Ok(png.to_vec())
}

/// `png` cut to `rect` (`x, y, width, height` in the screen's logical
/// pixels, `logical` its size), as a PNG: bounded to the screen and scaled
/// to the picture's pixels by `pikko_shell_core::screenshot::picture_rect`.
/// Nothing is written to disk.
pub fn crop_png(
    png: &[u8],
    rect: (u32, u32, u32, u32),
    logical: (u32, u32),
) -> Result<Vec<u8>, CaptureError> {
    let texture =
        gdk::Texture::from_bytes(&glib::Bytes::from(png)).map_err(|_| CaptureError::Encode)?;
    let (tw, th) = (texture.width() as u32, texture.height() as u32);
    let (x, y, w, h) = picture_rect(rect, logical, (tw, th)).ok_or(CaptureError::Nothing)?;
    if w == 0 || h == 0 || x.saturating_add(w) > tw || y.saturating_add(h) > th {
        return Err(CaptureError::Encode);
    }
    // Cairo's ARGB32 (little-endian B, G, R, A, premultiplied), 4 bytes a pixel.
    let stride = tw as usize * 4;
    let mut all = vec![0u8; stride * th as usize];
    texture.download(&mut all, stride);
    let mut cut = Vec::with_capacity(w as usize * h as usize * 4);
    for row in y..y + h {
        let start = row as usize * stride + x as usize * 4;
        cut.extend_from_slice(&all[start..start + w as usize * 4]);
    }
    let cropped = gdk::MemoryTexture::new(
        w as i32,
        h as i32,
        gdk::MemoryFormat::B8g8r8a8Premultiplied,
        &glib::Bytes::from_owned(cut),
        w as usize * 4,
    );
    let out = cropped.save_to_png_bytes();
    if out.is_empty() {
        return Err(CaptureError::Encode);
    }
    Ok(out.to_vec())
}

/// The GDK layout of a little-endian `wl_shm` format Pikko reads.
fn memory_format(f: wl_shm::Format) -> Option<gdk::MemoryFormat> {
    match f {
        wl_shm::Format::Xrgb8888 => Some(gdk::MemoryFormat::B8g8r8x8),
        wl_shm::Format::Argb8888 => Some(gdk::MemoryFormat::B8g8r8a8Premultiplied),
        wl_shm::Format::Xbgr8888 => Some(gdk::MemoryFormat::R8g8b8x8),
        wl_shm::Format::Abgr8888 => Some(gdk::MemoryFormat::R8g8b8a8Premultiplied),
        _ => None,
    }
}

/// Reads and dispatches events until `done` or `deadline`.
fn dispatch_until(
    conn: &Connection,
    queue: &mut EventQueue<State>,
    state: &mut State,
    deadline: Instant,
    done: impl Fn(&State) -> bool,
) -> Result<(), CaptureError> {
    let fail = |e: &dyn fmt::Display| CaptureError::Failed(e.to_string());
    loop {
        queue.dispatch_pending(state).map_err(|e| fail(&e))?;
        if done(state) {
            return Ok(());
        }
        conn.flush().map_err(|e| fail(&e))?;
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(CaptureError::Failed("the compositor didn't answer".into()));
        }
        let Some(guard) = conn.prepare_read() else {
            continue;
        };
        let ready = {
            let mut fds = [PollFd::from_borrowed_fd(
                guard.connection_fd(),
                PollFlags::IN,
            )];
            let timeout = Timespec::try_from(left).ok();
            match poll(&mut fds, timeout.as_ref()) {
                Ok(n) => n > 0,
                Err(rustix::io::Errno::INTR) => false,
                Err(e) => return Err(fail(&io::Error::from(e))),
            }
        };
        if ready {
            match guard.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(e))
                    if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(fail(&e)),
            }
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_output::WlOutput, ()> for State {
    fn event(
        state: &mut Self,
        output: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name } = event {
            state.names.push((output.clone(), name));
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwlrScreencopyFrameV1,
        event: zwlr_screencopy_frame_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let f = &mut state.frame;
        match event {
            zwlr_screencopy_frame_v1::Event::Buffer {
                format: WEnum::Value(format),
                width,
                height,
                stride,
            } => {
                f.shm.push((format, width, height, stride));
                // Before version 3 there is one buffer event and nothing after.
                if state.frame_version < 3 {
                    f.described = true;
                }
            }
            zwlr_screencopy_frame_v1::Event::BufferDone => f.described = true,
            zwlr_screencopy_frame_v1::Event::Flags {
                flags: WEnum::Value(flags),
            } => f.y_invert = flags.contains(zwlr_screencopy_frame_v1::Flags::YInvert),
            zwlr_screencopy_frame_v1::Event::Ready { .. } => f.ready = true,
            zwlr_screencopy_frame_v1::Event::Failed => f.failed = true,
            _ => {}
        }
    }
}

macro_rules! ignore_events {
    ($($t:ty),*) => {$(
        impl Dispatch<$t, ()> for State {
            fn event(
                _: &mut Self,
                _: &$t,
                _: <$t as Proxy>::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    )*};
}
ignore_events!(
    ZwlrScreencopyManagerV1,
    wl_shm::WlShm,
    wl_shm_pool::WlShmPool,
    wl_buffer::WlBuffer
);
