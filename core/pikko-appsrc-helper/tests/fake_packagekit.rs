//! A small PackageKit on a private connection, for the Ubuntu source's tests.
//! Everything in it is made up. It records every call, so a test can see what was asked.
#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use zbus::object_server::SignalEmitter;
use zbus::{ObjectPath, OwnedObjectPath, Variant};

pub const OK_EXIT: u32 = 1;
pub const FAILED_EXIT: u32 = 2;
pub const CANCELLED_EXIT: u32 = 3;
pub const INFO_INSTALLED: u32 = 1;
pub const INFO_AVAILABLE: u32 = 2;
pub const INFO_INSTALLING: u32 = 12;

pub const ERR_NO_NETWORK: u32 = 2;
pub const ERR_PACKAGE_NOT_FOUND: u32 = 8;
pub const ERR_DEP_RESOLUTION_FAILED: u32 = 13;
pub const ERR_TRANSACTION_CANCELLED: u32 = 17;
pub const ERR_CANNOT_GET_LOCK: u32 = 26;
pub const ERR_NO_SPACE_ON_DEVICE: u32 = 46;
pub const ERR_NOT_AUTHORIZED: u32 = 48;
pub const ERR_INTERNAL: u32 = 4;

/// What the secret text of every error looks like: it must never reach a card.
pub const SECRET_TEXT: &str = "SECRET-PK-DETAILS /var/lib/dpkg/lock-frontend";

/// (name, version, installed?, is an app?, size, summary)
pub const PACKAGES: &[(&str, &str, bool, bool, u64, &str)] = &[
    ("fakeapp", "1.2.3", false, true, 1_000_000, "A fake app"),
    (
        "fakeapp-data",
        "1.2.3",
        false,
        false,
        500_000,
        "Data for the fake app",
    ),
    ("libfake1", "9.9", false, false, 70_000, "A fake library"),
    (
        "installedapp",
        "2.0",
        true,
        true,
        3_000_000,
        "An app already here",
    ),
    (
        "installedlib",
        "2.0",
        true,
        false,
        40_000,
        "A library already here",
    ),
];

fn id_of(name: &str, version: &str, installed: bool) -> String {
    let data = if installed {
        "installed:ubuntu"
    } else {
        "resolute-main"
    };
    format!("{name};{version};amd64;{data}")
}

#[derive(Clone, Default)]
pub struct Scenario {
    /// An error code the install and remove transactions end with.
    pub fail_with: Option<u32>,
    /// Removing is refused because other packages depend on it.
    pub has_dependents: bool,
}

#[derive(Default)]
pub struct State {
    pub scenario: Scenario,
    pub calls: Mutex<Vec<String>>,
}

impl State {
    fn log(&self, s: String) {
        self.calls.lock().unwrap().push(s);
    }
}

struct Manager(Arc<State>);

#[zbus::interface(name = "org.freedesktop.PackageKit")]
impl Manager {
    fn create_transaction(&self) -> OwnedObjectPath {
        self.0.log("CreateTransaction".into());
        ObjectPath::try_from("/tx/1").unwrap().into()
    }
}

struct Tx(Arc<State>);

impl Tx {
    async fn emit_pkg(em: &SignalEmitter<'_>, info: u32, name: &str, version: &str, summary: &str) {
        let installed = info == INFO_INSTALLED;
        let _ = Tx::package(em, info, &id_of(name, version, installed), summary).await;
    }
}

#[zbus::interface(name = "org.freedesktop.PackageKit.Transaction")]
impl Tx {
    fn set_hints(&self, hints: Vec<String>) {
        self.0.log(format!("SetHints:{}", hints.join(",")));
    }

    async fn search_names(
        &self,
        filter: u64,
        values: Vec<String>,
        #[zbus(signal_emitter)] em: SignalEmitter<'_>,
    ) {
        self.search("SearchNames", filter, &values, false, &em)
            .await;
    }

    async fn search_details(
        &self,
        filter: u64,
        values: Vec<String>,
        #[zbus(signal_emitter)] em: SignalEmitter<'_>,
    ) {
        self.search("SearchDetails", filter, &values, true, &em)
            .await;
    }

    async fn get_packages(&self, filter: u64, #[zbus(signal_emitter)] em: SignalEmitter<'_>) {
        self.0.log(format!("GetPackages:filter={filter}"));
        for (name, ver, installed, app, _, summary) in PACKAGES {
            if *installed && (filter & GUI == 0 || *app) {
                Tx::emit_pkg(&em, INFO_INSTALLED, name, ver, summary).await;
            }
        }
        let _ = Tx::finished(&em, OK_EXIT, 5).await;
    }

    async fn get_details(
        &self,
        package_ids: Vec<String>,
        #[zbus(signal_emitter)] em: SignalEmitter<'_>,
    ) {
        self.0.log(format!("GetDetails:{}", package_ids.join(",")));
        for id in &package_ids {
            let name = id.split(';').next().unwrap_or("");
            if let Some(p) = PACKAGES.iter().find(|p| p.0 == name) {
                let mut d: HashMap<String, Variant<'_>> = HashMap::new();
                d.insert("package-id".into(), Variant::from(id.clone()));
                d.insert("summary".into(), Variant::from(p.5.to_string()));
                d.insert("size".into(), Variant::from(p.4));
                let _ = Tx::details(&em, d).await;
            }
        }
        let _ = Tx::finished(&em, OK_EXIT, 5).await;
    }

    async fn install_packages(
        &self,
        flags: u64,
        package_ids: Vec<String>,
        #[zbus(signal_emitter)] em: SignalEmitter<'_>,
    ) {
        self.0.log(format!(
            "InstallPackages:flags={flags}:{}",
            package_ids.join(",")
        ));
        if flags & SIMULATE != 0 {
            Tx::emit_pkg(&em, INFO_INSTALLING, "fakeapp", "1.2.3", "A fake app").await;
            Tx::emit_pkg(
                &em,
                INFO_INSTALLING,
                "fakeapp-data",
                "1.2.3",
                "Data for the fake app",
            )
            .await;
            let _ = Tx::finished(&em, OK_EXIT, 5).await;
            return;
        }
        if let Some(code) = self.0.scenario.fail_with {
            let _ = Tx::error_code(&em, code, SECRET_TEXT).await;
            let exit = if code == ERR_TRANSACTION_CANCELLED {
                CANCELLED_EXIT
            } else {
                FAILED_EXIT
            };
            let _ = Tx::finished(&em, exit, 5).await;
            return;
        }
        let id = package_ids.first().cloned().unwrap_or_default();
        Tx::emit_pkg(&em, 10, "fakeapp", "1.2.3", "A fake app").await;
        let _ = Tx::item_progress(&em, &id, 10, 40).await;
        Tx::emit_pkg(&em, INFO_INSTALLING, "fakeapp", "1.2.3", "A fake app").await;
        let _ = Tx::item_progress(&em, &id, 12, 100).await;
        let _ = Tx::finished(&em, OK_EXIT, 5).await;
    }

    async fn remove_packages(
        &self,
        flags: u64,
        package_ids: Vec<String>,
        allow_deps: bool,
        autoremove: bool,
        #[zbus(signal_emitter)] em: SignalEmitter<'_>,
    ) {
        self.0.log(format!(
            "RemovePackages:flags={flags}:allow_deps={allow_deps}:autoremove={autoremove}:{}",
            package_ids.join(",")
        ));
        if self.0.scenario.has_dependents && !allow_deps {
            let _ = Tx::error_code(&em, ERR_DEP_RESOLUTION_FAILED, SECRET_TEXT).await;
            let _ = Tx::finished(&em, FAILED_EXIT, 5).await;
            return;
        }
        let _ = Tx::finished(&em, OK_EXIT, 5).await;
    }

    #[zbus(signal)]
    async fn package(
        em: &SignalEmitter<'_>,
        info: u32,
        package_id: &str,
        summary: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn details(
        em: &SignalEmitter<'_>,
        data: HashMap<String, Variant<'_>>,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn item_progress(
        em: &SignalEmitter<'_>,
        id: &str,
        status: u32,
        percentage: u32,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn error_code(em: &SignalEmitter<'_>, code: u32, details: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn finished(em: &SignalEmitter<'_>, exit: u32, runtime: u32) -> zbus::Result<()>;
}

// Filter and flag bits are 1 << the enum value in PackageKit's pk-enum.h.
const GUI: u64 = 1 << 6;
const SIMULATE: u64 = 1 << 2;

impl Tx {
    async fn search(
        &self,
        which: &str,
        filter: u64,
        values: &[String],
        details_too: bool,
        em: &SignalEmitter<'_>,
    ) {
        self.0
            .log(format!("{which}:filter={filter}:{}", values.join(",")));
        let q = values.first().map(|v| v.to_lowercase()).unwrap_or_default();
        for (name, ver, installed, app, _, summary) in PACKAGES {
            let hit = name.contains(&q) || (details_too && summary.to_lowercase().contains(&q));
            if hit && (filter & GUI == 0 || *app) {
                let info = if *installed {
                    INFO_INSTALLED
                } else {
                    INFO_AVAILABLE
                };
                Tx::emit_pkg(em, info, name, ver, summary).await;
            }
        }
        let _ = Tx::finished(em, OK_EXIT, 5).await;
    }
}

/// How the helper under test should reach the fake.
#[derive(Clone)]
pub struct Endpoint {
    pub address: String,
    /// Private peer-to-peer socket (true) or a real message bus (false).
    pub p2p: bool,
}

pub struct Fake {
    pub endpoint: Endpoint,
    pub state: Arc<State>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
    _dir: Option<std::path::PathBuf>,
}

impl Drop for Fake {
    /// The name is released before the next test starts its own PackageKit.
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Fake {
    pub fn calls(&self) -> Vec<String> {
        self.state.calls.lock().unwrap().clone()
    }
}

/// `Some(address)` when the run was started under a real private bus (the Docker image).
fn real_bus() -> Option<String> {
    if std::env::var("PIKKO_TEST_REAL_BUS").is_ok() {
        std::env::var("DBUS_SYSTEM_BUS_ADDRESS").ok()
    } else {
        None
    }
}

/// Not PackageKit: lets a connection answer (with "unknown object") when nothing else is served.
struct Other;

#[zbus::interface(name = "org.example.Other")]
impl Other {
    fn nothing(&self) {}
}

fn with_objects(
    b: zbus::connection::Builder<'static>,
    state: &Arc<State>,
) -> zbus::connection::Builder<'static> {
    b.serve_at("/org/freedesktop/PackageKit", Manager(state.clone()))
        .serve_at("/tx/1", Tx(state.clone()))
}

/// Starts PackageKit with the given scenario. With `serve = false` nothing answers at all.
pub fn start(scenario: Scenario, serve: bool) -> Fake {
    let state = Arc::new(State {
        scenario,
        calls: Mutex::new(Vec::new()),
    });
    let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel::<()>();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Endpoint>();
    let st = state.clone();
    let bus = real_bus();
    let dir = if bus.is_none() {
        let d = std::env::temp_dir().join(format!(
            "pikko-fakepk-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let d = d.to_string_lossy().replace(['(', ')'], "");
        let d = std::path::PathBuf::from(d);
        std::fs::create_dir_all(&d).unwrap();
        Some(d)
    } else {
        None
    };
    let dir2 = dir.clone();
    let thread = std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            if let Some(addr) = bus {
                let mut b = zbus::connection::Builder::address(addr.as_str());
                if serve {
                    b = with_objects(b, &st).name("org.freedesktop.PackageKit");
                }
                let _conn = b.build().await.unwrap();
                ready_tx
                    .send(Endpoint {
                        address: addr,
                        p2p: false,
                    })
                    .unwrap();
                let _ = (&mut stop_rx).await;
            } else {
                let path = dir2.unwrap().join("pk.sock");
                let _ = std::fs::remove_file(&path);
                let listener = tokio::net::UnixListener::bind(&path).unwrap();
                ready_tx
                    .send(Endpoint {
                        address: format!("unix:path={}", path.display()),
                        p2p: true,
                    })
                    .unwrap();
                let mut keep = Vec::new();
                loop {
                    let accepted = tokio::select! {
                        a = listener.accept() => a,
                        _ = &mut stop_rx => break,
                    };
                    let Ok((stream, _)) = accepted else { break };
                    let guid = zbus::Guid::generate();
                    let mut b = zbus::connection::Builder::unix_stream(stream.into_std().unwrap())
                        .server(guid)
                        .p2p();
                    b = if serve {
                        with_objects(b, &st)
                    } else {
                        b.serve_at("/other", Other)
                    };
                    let conn = b.build().await.unwrap();
                    keep.push(conn);
                }
            }
        });
    });
    let endpoint = ready_rx.recv().unwrap();
    Fake {
        endpoint,
        state,
        stop: Some(stop_tx),
        thread: Some(thread),
        _dir: dir,
    }
}
