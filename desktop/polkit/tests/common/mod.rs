//! Shared helpers: tests run against the rig's polkit Authority mock on the
//! private system bus (docker/session-tests/t_polkit_core.sh starts it), with
//! the test connection playing polkitd.
#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use pikko_polkit::{
    AgentHandle, AgentOptions, HelperResult, HelperRunner, PromptAnswer, PromptRequest, PromptUi,
    serve,
};
use secrecy::{ExposeSecret, SecretString};
use zbus::Connection;
use zbus::Variant as Value;

pub const AGENT_PATH: &str = "/org/pikkoos/PolicyKit1/AuthenticationAgent";
pub const AGENT_IFACE: &str = "org.freedesktop.PolicyKit1.AuthenticationAgent";

pub fn block_on<F: std::future::Future>(f: F) -> F::Output {
    zbus::block_on(f)
}

pub async fn system() -> Connection {
    Connection::system()
        .await
        .expect("system bus: run these tests through desktop/docker/session-tests/t_polkit_core.sh")
}

pub fn my_uid() -> u32 {
    nix::unistd::getuid().as_raw()
}

/// A value no other test (or run) uses.
pub fn uniq(prefix: &str) -> String {
    static N: AtomicUsize = AtomicUsize::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "{prefix}-{}-{}-{nanos:x}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    )
}

/// A throwaway passphrase for this run, from the kernel's random source.
pub fn random_secret() -> String {
    let mut b = [0u8; 12];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b))
        .expect("urandom");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn calls_log() -> String {
    let p = std::env::var("PIKKO_POLKIT_CALLS")
        .expect("PIKKO_POLKIT_CALLS: run these tests through t_polkit_core.sh");
    std::fs::read_to_string(p).unwrap_or_default()
}

/// Waits up to 5 s for the mock's call log to contain `needle`.
pub fn log_has(needle: &str) -> bool {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        if calls_log().contains(needle) {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Polls without blocking the thread (the connections need it to run).
pub async fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        async_io::Timer::after(Duration::from_millis(20)).await;
    }
}

pub async fn pause(ms: u64) {
    async_io::Timer::after(Duration::from_millis(ms)).await;
}

// ---- captured tracing output ------------------------------------------------

static LOGS: Mutex<Vec<u8>> = Mutex::new(Vec::new());

struct Sink;
impl Write for Sink {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        LOGS.lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Everything traced so far in this test process (all levels, all crates).
pub fn captured_logs() -> String {
    String::from_utf8_lossy(&LOGS.lock().unwrap_or_else(|e| e.into_inner())).into_owned()
}

fn init_logs() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let sub = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .with_writer(|| Sink)
            .finish();
        let _ = tracing::subscriber::set_global_default(sub);
    });
}

// ---- the prompt ----------------------------------------------------------------

#[derive(Default)]
pub struct TestUi {
    answers: Mutex<VecDeque<PromptAnswer>>,
    asks: Mutex<Vec<(PromptRequest, Option<String>)>>,
    closes: AtomicUsize,
}

impl TestUi {
    pub fn new(answers: Vec<PromptAnswer>) -> Arc<Self> {
        Arc::new(Self {
            answers: Mutex::new(answers.into()),
            ..Default::default()
        })
    }
    pub fn push(&self, a: PromptAnswer) {
        self.answers.lock().unwrap().push_back(a);
    }
    pub fn asks(&self) -> Vec<(PromptRequest, Option<String>)> {
        self.asks.lock().unwrap().clone()
    }
    pub fn closes(&self) -> usize {
        self.closes.load(Ordering::SeqCst)
    }
}

pub fn pw(s: &str) -> PromptAnswer {
    PromptAnswer::Password(SecretString::from(s.to_owned()))
}

#[async_trait]
impl PromptUi for TestUi {
    /// Answers from the queue; with nothing queued it keeps the prompt open.
    async fn ask(&self, req: &PromptRequest, retry_note: Option<&str>) -> PromptAnswer {
        self.asks
            .lock()
            .unwrap()
            .push((req.clone(), retry_note.map(str::to_owned)));
        loop {
            if let Some(a) = self.answers.lock().unwrap().pop_front() {
                return a;
            }
            async_io::Timer::after(Duration::from_millis(10)).await;
        }
    }
    fn close(&self) {
        self.closes.fetch_add(1, Ordering::SeqCst);
    }
}

// ---- the helper ----------------------------------------------------------------

/// Checks the typed secret against a passphrase file, byte for byte.
pub struct FixtureHelper {
    file: std::path::PathBuf,
    pub uids: Mutex<Vec<u32>>,
}

impl FixtureHelper {
    pub fn new(passphrase: &str) -> Arc<Self> {
        let file = std::env::temp_dir().join(uniq("pikko-polkit-pass"));
        std::fs::write(&file, passphrase).expect("write passphrase");
        Arc::new(Self {
            file,
            uids: Mutex::new(Vec::new()),
        })
    }
}

impl Drop for FixtureHelper {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

#[async_trait]
impl HelperRunner for FixtureHelper {
    async fn verify(
        &self,
        uid: u32,
        _cookie: &str,
        ui: &dyn PromptUi,
        req: &PromptRequest,
    ) -> HelperResult {
        self.uids.lock().unwrap().push(uid);
        match ui.ask(req, None).await {
            PromptAnswer::Cancel => HelperResult::Cancelled,
            PromptAnswer::Password(p) => {
                let want = std::fs::read(&self.file).unwrap_or_default();
                if !want.is_empty() && p.expose_secret().as_bytes() == want.as_slice() {
                    HelperResult::Authenticated
                } else {
                    HelperResult::Failed
                }
            }
        }
    }
}

// ---- agent and caller ------------------------------------------------------------

pub struct Rig {
    pub agent_conn: Connection,
    pub caller: Connection,
    pub handle: Option<AgentHandle>,
    pub session_id: String,
}

impl Rig {
    pub fn agent_name(&self) -> String {
        self.agent_conn.unique_name().unwrap().to_string()
    }
}

/// Serves an agent on its own system-bus connection and returns it with a second
/// connection that plays polkitd.
pub async fn start(
    allowed_caller_uid: u32,
    ui: Arc<dyn PromptUi>,
    helper: Arc<dyn HelperRunner>,
) -> Rig {
    init_logs();
    let session_id = uniq("sess");
    let agent_conn = system().await;
    let handle = serve(
        &agent_conn,
        AgentOptions {
            session_id: session_id.clone(),
            allowed_caller_uid,
        },
        ui,
        helper,
    )
    .await
    .expect("serve");
    Rig {
        agent_conn,
        caller: system().await,
        handle: Some(handle),
        session_id,
    }
}

pub fn user_identity(uid: u32) -> (&'static str, HashMap<&'static str, Value<'static>>) {
    ("unix-user", HashMap::from([("uid", Value::U32(uid))]))
}

pub fn group_identity(gid: u32) -> (&'static str, HashMap<&'static str, Value<'static>>) {
    ("unix-group", HashMap::from([("gid", Value::U32(gid))]))
}

/// polkitd's BeginAuthentication call.
pub async fn begin(
    caller: &Connection,
    agent: &str,
    cookie: &str,
    message: &str,
    identities: Vec<(&'static str, HashMap<&'static str, Value<'static>>)>,
) -> zbus::Result<()> {
    let details = HashMap::from([("polkit.caller-pid", "4242"), ("program", "pkexec")]);
    caller
        .call_method(
            Some(agent),
            AGENT_PATH,
            Some(AGENT_IFACE),
            "BeginAuthentication",
            &(
                "org.pikkoos.test.action",
                message,
                "dialog-password",
                details,
                cookie,
                identities,
            ),
        )
        .await
        .map(|_| ())
}

pub async fn cancel(caller: &Connection, agent: &str, cookie: &str) -> zbus::Result<()> {
    caller
        .call_method(
            Some(agent),
            AGENT_PATH,
            Some(AGENT_IFACE),
            "CancelAuthentication",
            &(cookie,),
        )
        .await
        .map(|_| ())
}

/// The D-Bus error name of a failed call.
pub fn error_name(e: &zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(name, _, _) => name.to_string(),
        zbus::Error::FDO(f) => zbus::DBusError::name(&**f).to_string(),
        other => format!("{other:?}"),
    }
}
