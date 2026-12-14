//! The apps' restricted Wayland socket (security-context-v1).
//!
//! `pikko-session-start` connects to the real compositor socket, binds
//! `wp_security_context_manager_v1` and registers a listening socket at
//! `$XDG_RUNTIME_DIR/wayland-<N>` (the first free N >= 1; strictly confined
//! snaps may open only `wayland-[0-9]*` there). Every client that connects
//! there carries the security context, and labwc hides its privileged
//! globals (screencopy, layer shell, virtual input, …) from it. The
//! compositor keeps accepting on that socket until the write end of
//! `close_fd` is closed, so the returned [`AppsSocket`] holds it for the life
//! of the session. Like libwayland, the name is claimed by holding an
//! exclusive `flock` on `wayland-<N>.lock`, so no other server takes it.
//!
//! Known limitation (until `pikko-labwc`, sub-project 2): stock labwc keeps
//! the real socket at its default, guessable name (`wayland-0`). Ordinary
//! apps are never told that name (systemd, D-Bus activation and autostart
//! get the apps' socket), but an unsandboxed process of the same user can
//! still connect to it directly. Sandboxed apps (snaps, Flatpaks) cannot.

use std::fs;
use std::io;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry;
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::wp::security_context::v1::client::{
    wp_security_context_manager_v1::WpSecurityContextManagerV1,
    wp_security_context_v1::WpSecurityContextV1,
};

/// The security context every apps-socket client carries.
pub const SANDBOX_ENGINE: &str = "org.pikkoos.session";
pub const APP_ID: &str = "pikko.apps";
pub const INSTANCE_ID: &str = "session";

/// A bound `wayland-<N>` socket and its held lock. Dropping it removes the
/// socket file, then the lock file, as libwayland does.
struct Claimed {
    name: String,
    path: PathBuf,
    lock_path: PathBuf,
    listener: UnixListener,
    _lock: fs::File,
}

impl Drop for Claimed {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_file(&self.lock_path);
    }
}

/// Owns the restricted socket: the write end of `close_fd`, the socket
/// file and its lock. Dropping it closes the listener in the compositor and
/// removes both files.
pub struct AppsSocket {
    _close_write: OwnedFd,
    claimed: Claimed,
}

impl AppsSocket {
    /// The name ordinary apps get as `WAYLAND_DISPLAY` (`wayland-<N>`).
    pub fn name(&self) -> &str {
        &self.claimed.name
    }

    pub fn path(&self) -> &Path {
        &self.claimed.path
    }
}

/// The connection to the real compositor socket, kept open for the session.
/// [`CompositorLink::run`] reads its events until the compositor goes away.
pub struct CompositorLink {
    _conn: Connection,
    queue: EventQueue<State>,
    state: State,
}

impl CompositorLink {
    /// Dispatches events until the connection fails (labwc exited), then
    /// returns the reason.
    pub fn run(mut self) -> io::Error {
        loop {
            if let Err(e) = self.queue.blocking_dispatch(&mut self.state) {
                return io::Error::other(format!("the compositor connection ended: {e}"));
            }
        }
    }
}

pub struct State;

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

delegate_noop!(State: ignore WpSecurityContextManagerV1);
delegate_noop!(State: ignore WpSecurityContextV1);

fn err(what: &str, e: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("{what}: {e}"))
}

/// libwayland's way to take a socket name: lock `<name>.lock` with an
/// exclusive non-blocking `flock`; if that works, any `<name>` file left
/// there is stale and is replaced. A name whose lock another server holds
/// is skipped.
fn claim(runtime_dir: &Path, real_display: &Path) -> io::Result<Claimed> {
    for name in crate::env::apps_socket_candidates(runtime_dir, real_display) {
        let path = runtime_dir.join(&name);
        let lock_path = runtime_dir.join(format!("{name}.lock"));
        let Ok(lock) = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .mode(0o660)
            .custom_flags(libc::O_CLOEXEC)
            .open(&lock_path)
        else {
            continue;
        };
        // SAFETY: flock on an fd this function owns; no memory is involved.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            continue;
        }
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => continue,
        }
        let Ok(listener) = UnixListener::bind(&path) else {
            continue;
        };
        return Ok(Claimed {
            name,
            path,
            lock_path,
            listener,
            _lock: lock,
        });
    }
    Err(io::Error::other(format!(
        "no free wayland-<N> name in {}",
        runtime_dir.display()
    )))
}

/// Connects to the real socket at `real_display` (an absolute path) and
/// makes the first free `runtime_dir/wayland-<N>` (N >= 1, never the real
/// socket) the restricted socket.
pub fn create(real_display: &Path, runtime_dir: &Path) -> io::Result<(AppsSocket, CompositorLink)> {
    let stream = UnixStream::connect(real_display)
        .map_err(|e| err(&format!("can't connect to {}", real_display.display()), e))?;
    let conn =
        Connection::from_socket(stream).map_err(|e| err("can't start a Wayland connection", e))?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn)
        .map_err(|e| err("can't read the compositor's globals", e))?;
    let qh = queue.handle();
    let manager: WpSecurityContextManagerV1 = globals
        .bind(&qh, 1..=1, ())
        .map_err(|e| err("the compositor offers no wp_security_context_manager_v1", e))?;

    let claimed = claim(runtime_dir, real_display)?;
    let listener = &claimed.listener;

    let (close_read, close_write) = crate::systemd::pipe()?;
    let context = manager.create_listener(listener.as_fd(), close_read.as_fd(), &qh, ());
    context.set_sandbox_engine(SANDBOX_ENGINE.to_string());
    context.set_app_id(APP_ID.to_string());
    context.set_instance_id(INSTANCE_ID.to_string());
    context.commit();
    context.destroy();
    manager.destroy();
    // The round trip makes sure the compositor took the listener (a protocol
    // error would end the connection here).
    let mut state = State;
    queue
        .roundtrip(&mut state)
        .map_err(|e| err("the compositor refused the apps' socket", e))?;
    // The compositor has its own copy of the read end now.
    drop(close_read);

    Ok((
        AppsSocket {
            _close_write: close_write,
            claimed,
        },
        CompositorLink {
            _conn: conn,
            queue,
            state,
        },
    ))
}
