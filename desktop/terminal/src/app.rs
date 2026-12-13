//! The application: one process (GApplication `org.pikkoos.Terminal`), the
//! shared context every window and pane reads, and the fixed command line.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use gtk4::prelude::*;
use gtk4::{gio, glib};
use pikko_appmenu::client::AppMenuClient;
use pikko_apps_core::appmenu;
use pikko_apps_core::term::history::History;
use pikko_apps_core::term::profiles::{Config, Profile, Scheme, available_shells};

use crate::scheme::System;
use crate::window::Window;

pub const APP_ID: &str = "org.pikkoos.Terminal";
const SYSTEM_DATA: &str = "/usr/share/pikko/terminal";

/// The command line: two options, nothing else (no `-e`, no command).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub working_directory: Option<String>,
    pub profile: Option<String>,
}

impl Args {
    pub fn parse(args: &[String]) -> Result<Args, String> {
        let mut out = Args::default();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            let (name, inline) = match a.split_once('=') {
                Some((n, v)) if n.starts_with("--") => (n, Some(v.to_string())),
                _ => (a.as_str(), None),
            };
            let slot = match name {
                "--working-directory" => &mut out.working_directory,
                "--profile" => &mut out.profile,
                _ => return Err(format!("unknown argument '{a}'")),
            };
            let value = match inline {
                Some(v) => v,
                None => it
                    .next()
                    .cloned()
                    .ok_or_else(|| format!("{name} needs a value"))?,
            };
            if value.is_empty() || value.contains('\0') {
                return Err(format!("{name} needs a value"));
            }
            *slot = Some(value);
        }
        Ok(out)
    }
}

/// Shared by every window and pane of the process.
pub struct Ctx {
    pub config: RefCell<Config>,
    pub config_path: PathBuf,
    pub data_dir: PathBuf,
    pub system: System,
    pub windows: RefCell<Vec<Rc<Window>>>,
    /// Bytes this code wrote to a pty through `Pane::feed_child` / `paste`.
    pub pty_bytes_fed: Cell<u64>,
    pub last_title: RefCell<String>,
    /// Returns fed because no `line` event came in time.
    pub guard_timeouts: Cell<u64>,
    /// The window that was active last: the menu bar holds the keyboard
    /// while an item is chosen, so no window is active then.
    pub last_active: RefCell<Weak<Window>>,
    /// Commands run, by folder, for the ghost suggestion. Read from and written to one local
    /// file; never sent anywhere.
    pub history: RefCell<History>,
    pub history_path: PathBuf,
}

pub fn default_profile(shell: &str) -> Profile {
    Profile {
        id: "default".into(),
        name: "Default".into(),
        shell: shell.into(),
        font: "IBM Plex Mono".into(),
        size: 11,
        scheme: Scheme::FollowSystem,
        start_dir: None,
        copy_on_select: false,
    }
}

fn shell_ok(shell: &str) -> bool {
    let etc = std::fs::read_to_string("/etc/shells").unwrap_or_default();
    available_shells(&etc, &|p| Path::new(p).is_file())
        .iter()
        .any(|s| s == shell)
}

/// The person's own shell, or bash.
pub fn user_shell() -> String {
    match std::env::var("SHELL") {
        Ok(s) if shell_ok(&s) => s,
        _ => "/bin/bash".into(),
    }
}

/// A profile's shell if `/etc/shells` lists it and it exists, else the
/// person's own shell. Never anything else (5.3.2).
pub fn resolve_shell(wanted: &str) -> String {
    if shell_ok(wanted) {
        wanted.to_string()
    } else {
        user_shell()
    }
}

impl Ctx {
    pub fn new() -> Rc<Ctx> {
        let config_path = glib::user_config_dir().join("pikko").join("terminal.json");
        let mut config = std::fs::read_to_string(&config_path)
            .ok()
            .and_then(|t| Config::parse(&t).ok())
            .unwrap_or_default();
        if config.profiles.is_empty() {
            let _ = config.add_profile(default_profile(&user_shell()));
        }
        let history_path = glib::user_data_dir()
            .join("pikko")
            .join("terminal-history.jsonl");
        let history = std::fs::read_to_string(&history_path)
            .map(|t| History::from_text(&t))
            .unwrap_or_default();
        #[cfg(feature = "test-hooks")]
        let data_dir = std::env::var_os("PIKKO_TERMINAL_DATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(SYSTEM_DATA));
        #[cfg(not(feature = "test-hooks"))]
        let data_dir = PathBuf::from(SYSTEM_DATA);
        Rc::new(Ctx {
            config: RefCell::new(config),
            config_path,
            data_dir,
            system: System::new(),
            windows: RefCell::new(Vec::new()),
            pty_bytes_fed: Cell::new(0),
            last_title: RefCell::new(String::new()),
            guard_timeouts: Cell::new(0),
            last_active: RefCell::new(Weak::new()),
            history: RefCell::new(history),
            history_path,
        })
    }

    /// The profile with this id, else the default one, else the first.
    pub fn profile(&self, id: Option<&str>) -> Profile {
        let c = self.config.borrow();
        let pick = |want: Option<&str>| want.and_then(|w| c.profiles.iter().find(|p| p.id == w));
        pick(id)
            .or_else(|| pick(c.default_profile.as_deref()))
            .or_else(|| c.profiles.first())
            .cloned()
            .unwrap_or_else(|| default_profile(&user_shell()))
    }

    pub fn save_config(&self) -> std::io::Result<()> {
        if let Some(dir) = self.config_path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&self.config_path, self.config.borrow().to_json())
    }

    /// Notes a command that ran in `cwd` for the ghost suggestion, and keeps the file.
    pub fn record_history(&self, command: &str, cwd: &str) {
        if !self.history.borrow_mut().record(command, cwd) {
            return;
        }
        let text = self.history.borrow().to_text();
        if let Some(dir) = self.history_path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Private to the person: the file is theirs alone.
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&self.history_path)
        {
            let _ = f.write_all(text.as_bytes());
        }
    }

    /// The saved-commands list changed: every window's panel shows it again.
    pub fn refresh_saved(&self) {
        let ws: Vec<_> = self.windows.borrow().clone();
        for w in ws {
            w.refresh_saved();
        }
    }

    pub fn active_window(&self) -> Option<Rc<Window>> {
        let ws = self.windows.borrow();
        ws.iter()
            .find(|w| w.win.is_active())
            .or_else(|| ws.last())
            .cloned()
    }

    /// Re-applies fonts, colours and options to every pane.
    pub fn refresh_all(&self) {
        let ws: Vec<_> = self.windows.borrow().clone();
        for w in ws {
            w.refresh();
        }
    }
}

fn open_window(ctx: &Rc<Ctx>, app: &gtk4::Application, args: &Args, cwd: Option<&Path>) {
    let dir = args.working_directory.as_deref().map(|d| {
        let p = Path::new(d);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            cwd.map(|c| c.join(p)).unwrap_or_else(|| p.to_path_buf())
        }
    });
    let dir = dir
        .filter(|d| d.is_dir())
        .map(|d| d.to_string_lossy().into_owned());
    let profile = ctx.profile(args.profile.as_deref());
    let w = Window::new(ctx, app);
    let (ctx_weak, win_weak) = (Rc::downgrade(ctx), Rc::downgrade(&w));
    w.win.connect_is_active_notify(move |win| {
        if win.is_active()
            && let (Some(ctx), Some(w)) = (ctx_weak.upgrade(), win_weak.upgrade())
        {
            *ctx.last_active.borrow_mut() = Rc::downgrade(&w);
        }
    });
    w.add_tab(&profile, dir.as_deref());
    ctx.windows.borrow_mut().push(w.clone());
    w.win.present();
}

/// Publishes the Terminal's menu to the menu bar and hears which item was
/// chosen (the same bus service the other apps use).
fn start_menu(ctx: &Rc<Ctx>, app: &gtk4::Application) {
    let Some(groups) = appmenu::builtin(APP_ID) else {
        return;
    };
    let client = match AppMenuClient::connect(APP_ID) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("pikko-terminal: no app menu: {e}");
            return;
        }
    };
    let (tx, rx) = async_channel::unbounded::<String>();
    client.on_activate(move |item| {
        let _ = tx.try_send(item);
    });
    if let Err(e) = client.publish(&groups) {
        eprintln!("pikko-terminal: app menu refused: {e}");
        return;
    }
    let (ctx, app) = (Rc::downgrade(ctx), app.downgrade());
    glib::MainContext::default().spawn_local(async move {
        // The client lives as long as this loop: the process.
        let _client = client;
        while let Ok(item) = rx.recv().await {
            let (Some(ctx), Some(app)) = (ctx.upgrade(), app.upgrade()) else {
                return;
            };
            if item == "file.new_window" {
                open_window(&ctx, &app, &Args::default(), None);
                continue;
            }
            let target = ctx
                .last_active
                .borrow()
                .upgrade()
                .or_else(|| ctx.active_window());
            if let Some(w) = target {
                w.menu_item(&item);
            }
        }
    });
}

pub fn build() -> gtk4::Application {
    let app = gtk4::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    let ctx = Ctx::new();

    {
        let ctx = ctx.clone();
        ctx.clone().system.watch(move || ctx.refresh_all());
    }

    {
        let ctx = ctx.clone();
        app.connect_startup(move |app| start_menu(&ctx, app));
    }

    #[cfg(feature = "test-hooks")]
    {
        let ctx = ctx.clone();
        app.connect_startup(move |app| {
            if let Some(conn) = app.dbus_connection()
                && let Err(e) = crate::test_hooks::register(&ctx, &conn)
            {
                eprintln!("pikko-terminal: test hooks: {e}");
            }
        });
    }

    app.connect_command_line(move |app, cl| {
        let args: Vec<String> = cl
            .arguments()
            .iter()
            .skip(1)
            .filter_map(|a| a.to_str().map(String::from))
            .collect();
        match Args::parse(&args) {
            Ok(a) => {
                let cwd = cl.cwd();
                open_window(&ctx, app, &a, cwd.as_deref());
                0.into()
            }
            Err(e) => {
                eprintln!("pikko-terminal: {e}");
                2.into()
            }
        }
    });
    app
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Result<Args, String> {
        Args::parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn two_fixed_options_only() {
        assert_eq!(p(&[]), Ok(Args::default()));
        let a = p(&["--working-directory", "/tmp", "--profile=zsh"]).unwrap();
        assert_eq!(a.working_directory.as_deref(), Some("/tmp"));
        assert_eq!(a.profile.as_deref(), Some("zsh"));
    }

    #[test]
    fn no_dash_e_and_no_command() {
        assert!(p(&["-e", "ls"]).is_err());
        assert!(p(&["--", "ls"]).is_err());
        assert!(p(&["ls"]).is_err());
        assert!(p(&["--command=ls"]).is_err());
        assert!(p(&["--profile"]).is_err());
        assert!(p(&["--profile="]).is_err());
    }
}
