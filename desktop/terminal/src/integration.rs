//! The per-pane FIFO the shell integration reports through.
//!
//! The shell's events arrive only here, never as escape sequences in the
//! terminal's output: VTE's own shell signals carry no nonce, so program
//! output could forge them. The FIFO is `$XDG_RUNTIME_DIR/pikko/term-<nonce>.fifo`,
//! mode 0600, with a fresh 128-bit nonce per pane. It is held open for reading
//! and writing, so a shell's write never blocks, and removed when the pane
//! closes. A line with any other nonce is dropped.

use std::cell::RefCell;
use std::ffi::CString;
use std::io::Read;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{gio, glib};
use pikko_apps_core::term::events::{MAX_LINE_BYTES, ShellEvent, parse_line};

/// The private key sequence ESC [ 2 7 0 0 1 ~ the shell binds to the typed-line report.
pub const LINE_REPORT_KEYS: &[u8] = b"\x1b[27001~";

pub struct Channel {
    path: PathBuf,
    /// Keeps a writer open, so the reader never sees end of file.
    _hold: OwnedFd,
    cancel: gio::Cancellable,
    pub nonce: String,
}

fn random_nonce() -> Option<String> {
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .ok()?
        .read_exact(&mut bytes)
        .ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Splits a byte stream into lines. A line longer than the wire limit is
/// dropped whole, never cut.
struct Lines {
    buf: Vec<u8>,
    skipping: bool,
}

impl Lines {
    fn push(&mut self, chunk: &[u8], out: &mut Vec<String>) {
        for &b in chunk {
            if b == b'\n' {
                if !self.skipping
                    && let Ok(s) = String::from_utf8(std::mem::take(&mut self.buf))
                {
                    out.push(s);
                }
                self.buf.clear();
                self.skipping = false;
            } else if !self.skipping {
                if self.buf.len() >= MAX_LINE_BYTES + 2 {
                    self.buf.clear();
                    self.skipping = true;
                } else {
                    self.buf.push(b);
                }
            }
        }
    }
}

fn pump(
    stream: gio::InputStream,
    cancel: gio::Cancellable,
    lines: Rc<RefCell<Lines>>,
    on_event: Rc<dyn Fn(ShellEvent)>,
    nonce: Rc<String>,
) {
    let (s, c, l, f, n) = (
        stream.clone(),
        cancel.clone(),
        lines.clone(),
        on_event.clone(),
        nonce.clone(),
    );
    stream.read_bytes_async(4096, glib::Priority::DEFAULT, Some(&cancel), move |res| {
        let Ok(bytes) = res else { return };
        if bytes.is_empty() {
            return;
        }
        let mut out = Vec::new();
        l.borrow_mut().push(&bytes, &mut out);
        for line in out {
            if let Some(ev) = parse_line(&line, &n) {
                f(ev);
            }
        }
        pump(s, c, l, f, n);
    });
}

fn open_fifo(dir: &Path, nonce: &str) -> Option<(PathBuf, OwnedFd)> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .ok()?;
    let meta = std::fs::metadata(dir).ok()?;
    // SAFETY: a plain call with no arguments.
    if meta.uid() != unsafe { libc::getuid() } {
        return None;
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).ok()?;
    let path = dir.join(format!("term-{nonce}.fifo"));
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `c` is a valid NUL-terminated path.
    if unsafe { libc::mkfifo(c.as_ptr(), 0o600) } != 0 {
        return None;
    }
    // SAFETY: same path; O_RDWR so a shell's write never blocks.
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    if fd < 0 {
        let _ = std::fs::remove_file(&path);
        return None;
    }
    // SAFETY: `fd` is a fresh descriptor nothing else owns.
    Some((path, unsafe { OwnedFd::from_raw_fd(fd) }))
}

impl Channel {
    /// Makes the FIFO and starts reading it. `None` when the runtime folder
    /// cannot be used: the pane then runs with no integration.
    pub fn open(on_event: impl Fn(ShellEvent) + 'static) -> Option<Channel> {
        let nonce = random_nonce()?;
        let dir = glib::user_runtime_dir().join("pikko");
        let (path, fd) = open_fifo(&dir, &nonce)?;
        let cancel = gio::Cancellable::new();
        let lines = Rc::new(RefCell::new(Lines {
            buf: Vec::new(),
            skipping: false,
        }));
        let on_event: Rc<dyn Fn(ShellEvent)> = Rc::new(on_event);
        let shared_nonce = Rc::new(nonce.clone());
        // Opening for reading cannot block: the descriptor we hold is a writer.
        let c = cancel.clone();
        gio::File::for_path(&path).read_async(glib::Priority::DEFAULT, Some(&cancel), move |res| {
            if let Ok(stream) = res {
                pump(stream.upcast(), c, lines, on_event, shared_nonce);
            }
        });
        Some(Channel {
            path,
            _hold: fd,
            cancel,
            nonce,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        self.cancel.cancel();
        let _ = std::fs::remove_file(&self.path);
    }
}
