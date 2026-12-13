//! The shell as NetworkManager's secret agent: when NetworkManager needs a
//! Wi-Fi password it asks the shell, which shows the native prompt
//! ([`crate::native::secret_prompt`]) and hands the password straight back
//! to NetworkManager. The password never enters web code, is never logged,
//! and is not kept: NetworkManager stores it (the shell answers
//! `SaveSecrets` and `DeleteSecrets` with nothing to do).
//!
//! The agent is `org.freedesktop.NetworkManager.SecretAgent` at
//! [`PATH`] on the shell's own system-bus connection, registered with
//! `AgentManager.RegisterWithCapabilities("org.pikkoos.shell", 0)`. Only
//! NetworkManager (the owner of its bus name) may ask; anyone else gets
//! `PermissionDenied`, and no prompt.
//!
//! - `GetSecrets` for a Wi-Fi password (`802-11-wireless-security`, PSK or
//!   SAE, interaction allowed) shows the prompt and returns `{psk}`;
//!   **Cancel** (or Esc) returns `UserCanceled`. Anything else returns
//!   `NoSecrets`. One prompt at a time; the others wait their turn.
//! - `CancelGetSecrets` closes that request's prompt (`AgentCanceled`).
//! - The shell exiting, however it ends, takes its bus connection and the
//!   agent with it: NetworkManager sees the name go, treats the pending
//!   request as cancelled and can ask again (review focus 5). Nothing is
//!   approved on the way out.
//! - NetworkManager starting again forgets its agents: the shell registers
//!   again whenever NetworkManager's name gets a new owner.

use std::cell::RefCell;
use std::collections::HashMap;
use std::pin::pin;
use std::rc::Rc;
use std::sync::OnceLock;

use async_channel::{Receiver, Sender};
use futures_util::StreamExt;
use futures_util::future::{Either, select};
use gtk4::glib;
use pikko_shell_core::wifi::{
    Cancelled, SecretAsk, SecretKey, SecretQueue, WIFI_SECURITY, prompt_title, secret_ask,
};
use zbus::message::{Header, Type as MessageType};
use zbus::names::BusName;
use zbus::{Connection, DBusError, MatchRule, MessageStream, OwnedObjectPath, OwnedVariant};

use crate::native::secret_prompt;
use crate::services::status::{Follow, system_bus_loop};

/// Where the agent lives on the shell's connection (fixed by NetworkManager).
pub const PATH: &str = "/org/freedesktop/NetworkManager/SecretAgent";
/// The name the agent registers under.
pub const IDENTIFIER: &str = "org.pikkoos.shell";
const NM: &str = "org.freedesktop.NetworkManager";
const AGENT_MANAGER_PATH: &str = "/org/freedesktop/NetworkManager/AgentManager";
const AGENT_MANAGER: &str = "org.freedesktop.NetworkManager.AgentManager";

/// NetworkManager's secret-agent errors (`NMSecretAgentError`).
#[derive(DBusError, Debug)]
#[zbus(prefix = "org.freedesktop.NetworkManager.SecretAgent")]
pub enum AgentError {
    #[zbus(error)]
    ZBus(zbus::Error),
    PermissionDenied(String),
    UserCanceled(String),
    AgentCanceled(String),
    NoSecrets(String),
    Failed(String),
}

/// How a prompt ended. No `Debug`: it may hold the password.
enum Answer {
    Password(glib::GString),
    UserCanceled,
    AgentCanceled,
}

/// One request waiting for (or on) the prompt.
struct Pending {
    network: String,
    retry: bool,
    reply: Sender<Answer>,
}

/// From the agent (zbus's thread) to the prompt (GTK's main loop).
enum ToUi {
    Ask { key: SecretKey, pending: Pending },
    Cancel { key: SecretKey },
}

/// Set once by [`start`]; every connection's agent sends here.
static ASKS: OnceLock<Sender<ToUi>> = OnceLock::new();

pub struct Agent {
    asks: Sender<ToUi>,
}

/// The connection's settings as NetworkManager sends them.
type Settings = HashMap<String, HashMap<String, OwnedVariant>>;

#[zbus::interface(name = "org.freedesktop.NetworkManager.SecretAgent")]
impl Agent {
    // NetworkManager's signature (five arguments), plus the caller's header
    // and the connection to check who it is.
    #[allow(clippy::too_many_arguments)]
    async fn get_secrets(
        &self,
        connection: Settings,
        connection_path: OwnedObjectPath,
        setting_name: String,
        _hints: Vec<String>,
        flags: u32,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<Settings, AgentError> {
        from_network_manager(&header, conn).await?;
        let key_mgmt = text_of(&connection, WIFI_SECURITY, "key-mgmt");
        let id = text_of(&connection, "connection", "id");
        let ssid = connection
            .get("802-11-wireless")
            .and_then(|w| w.get("ssid"))
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| Vec::<u8>::try_from(v).ok());
        let ask = secret_ask(
            &setting_name,
            flags,
            key_mgmt.as_deref(),
            ssid.as_deref(),
            id.as_deref(),
        );
        let SecretAsk::Prompt { network, retry } = ask else {
            return Err(AgentError::NoSecrets(
                "Plutos has no secrets for this.".into(),
            ));
        };
        let (reply, answer) = async_channel::bounded(1);
        let key = SecretKey {
            connection_path: connection_path.to_string(),
            setting_name,
        };
        let pending = Pending {
            network,
            retry,
            reply,
        };
        self.asks
            .send(ToUi::Ask { key, pending })
            .await
            .map_err(|_| AgentError::Failed("The shell is stopping.".into()))?;
        match answer.recv().await {
            Ok(Answer::Password(password)) => {
                let psk = OwnedVariant::try_from(zbus::Variant::from(password.as_str()))?;
                drop(password);
                let setting = HashMap::from([("psk".to_owned(), psk)]);
                Ok(HashMap::from([(WIFI_SECURITY.to_owned(), setting)]))
            }
            Ok(Answer::UserCanceled) => Err(AgentError::UserCanceled("Cancelled.".into())),
            Ok(Answer::AgentCanceled) | Err(_) => Err(AgentError::AgentCanceled(
                "The request was withdrawn.".into(),
            )),
        }
    }

    async fn cancel_get_secrets(
        &self,
        connection_path: OwnedObjectPath,
        setting_name: String,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(), AgentError> {
        from_network_manager(&header, conn).await?;
        let key = SecretKey {
            connection_path: connection_path.to_string(),
            setting_name,
        };
        let _ = self.asks.send(ToUi::Cancel { key }).await;
        Ok(())
    }

    /// Nothing to keep: NetworkManager stores the secrets itself.
    async fn save_secrets(
        &self,
        _connection: Settings,
        _connection_path: OwnedObjectPath,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(), AgentError> {
        from_network_manager(&header, conn).await
    }

    /// Nothing kept, so nothing to delete.
    async fn delete_secrets(
        &self,
        _connection: Settings,
        _connection_path: OwnedObjectPath,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(), AgentError> {
        from_network_manager(&header, conn).await
    }
}

/// Only NetworkManager may talk to the agent: the call's sender must own
/// NetworkManager's bus name now.
async fn from_network_manager(header: &Header<'_>, conn: &Connection) -> Result<(), AgentError> {
    let denied = || AgentError::PermissionDenied("Only NetworkManager may ask.".into());
    let sender = header.sender().ok_or_else(denied)?;
    let bus = zbus::fdo::DBusProxy::new(conn).await?;
    let owner = bus
        .get_name_owner(BusName::try_from(NM)?)
        .await
        .map_err(|_| denied())?;
    if owner.as_str() == sender.as_str() {
        Ok(())
    } else {
        Err(denied())
    }
}

/// A string setting (`key-mgmt`, the connection's `id`).
fn text_of(settings: &Settings, setting: &str, key: &str) -> Option<String> {
    let v = settings.get(setting)?.get(key)?;
    <&str>::try_from(v).ok().map(str::to_owned)
}

/// Exports the agent on `conn` and registers it with NetworkManager's
/// agent manager. [`start`] must have run (it owns the prompt's side).
pub async fn register(conn: &Connection) -> zbus::Result<()> {
    let asks = ASKS
        .get()
        .cloned()
        .ok_or_else(|| zbus::Error::Failure("the secret agent isn't started".into()))?;
    // Already there (NetworkManager came back): the same agent stays.
    conn.object_server().at(PATH, Agent { asks }).await?;
    register_with_nm(conn).await
}

async fn register_with_nm(conn: &Connection) -> zbus::Result<()> {
    conn.call_method(
        Some(NM),
        AGENT_MANAGER_PATH,
        Some(AGENT_MANAGER),
        "RegisterWithCapabilities",
        &(IDENTIFIER, 0u32),
    )
    .await
    .map(drop)
}

/// Starts the agent: the prompt's side on GTK's main loop, and the agent on
/// the system bus, registered now and again whenever NetworkManager (or
/// the system bus) comes back.
pub fn start() {
    let (tx, rx) = async_channel::unbounded();
    if ASKS.set(tx).is_err() {
        return;
    }
    let ctx = glib::MainContext::default();
    ctx.spawn_local(prompts(rx));
    ctx.spawn_local(system_bus_loop("Wi-Fi passwords", follow));
}

/// One system-bus connection's life: register, then again each time
/// NetworkManager's name gets a new owner, until the connection ends.
async fn follow(conn: Connection) -> Follow {
    let rule = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.DBus")
        .interface("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .arg(0, NM)
        .build();
    let Ok(rule) = rule else {
        return Follow::Ended { started: false };
    };
    let Ok(mut owners) = MessageStream::for_match_rule(rule, &conn, None).await else {
        return Follow::Ended { started: false };
    };
    let mut said = false;
    let mut started = match register(&conn).await {
        Ok(()) => true,
        Err(e) => {
            said = true;
            eprintln!("pikko-shell: not NetworkManager's secret agent yet ({e}); waiting for it");
            false
        }
    };
    while let Some(msg) = owners.next().await {
        let Ok(msg) = msg else { continue };
        let Ok((_, _, new)) = msg.body().deserialize::<(String, String, String)>() else {
            continue;
        };
        if new.is_empty() {
            continue;
        }
        match register_with_nm(&conn).await {
            Ok(()) => started = true,
            Err(e) if !said => {
                said = true;
                eprintln!("pikko-shell: NetworkManager refused the secret agent: {e}");
            }
            Err(_) => {}
        }
    }
    Follow::Ended { started }
}

/// The prompt's side: requests in order, one prompt at a time.
#[derive(Default)]
struct Prompts {
    queue: RefCell<SecretQueue<Pending>>,
    /// Closes the prompt on screen (its request was withdrawn).
    withdraw: RefCell<Option<Sender<()>>>,
}

async fn prompts(rx: Receiver<ToUi>) {
    let ui = Rc::new(Prompts::default());
    while let Ok(msg) = rx.recv().await {
        match msg {
            ToUi::Ask { key, pending } => {
                let now = ui.queue.borrow_mut().push(key, pending);
                if let Some(pending) = now {
                    show(&ui, pending);
                }
            }
            ToUi::Cancel { key } => {
                let found = ui.queue.borrow_mut().cancel(&key);
                match found {
                    Cancelled::Showing => {
                        if let Some(w) = ui.withdraw.borrow_mut().take() {
                            let _ = w.try_send(());
                        }
                    }
                    Cancelled::Waiting(gone) => {
                        for p in gone {
                            let _ = p.reply.try_send(Answer::AgentCanceled);
                        }
                    }
                    Cancelled::Nothing => {}
                }
            }
        }
    }
}

/// Shows the prompt for `pending` (or skips it if nobody waits for the
/// answer any more), answers it, then shows the next one.
fn show(ui: &Rc<Prompts>, pending: Pending) {
    if pending.reply.is_closed() {
        let next = ui.queue.borrow_mut().done();
        if let Some(next) = next {
            show(ui, next);
        }
        return;
    }
    let (withdraw, withdrawn) = async_channel::bounded::<()>(1);
    *ui.withdraw.borrow_mut() = Some(withdraw);
    let ui = ui.clone();
    glib::MainContext::default().spawn_local(async move {
        let prompt = secret_prompt::ask(prompt_title(pending.retry), &pending.network);
        // Withdrawn: the prompt future is dropped, which closes the prompt.
        let answer = match select(pin!(prompt), pin!(withdrawn.recv())).await {
            Either::Left((Some(password), _)) => Answer::Password(password),
            Either::Left((None, _)) => Answer::UserCanceled,
            Either::Right(_) => Answer::AgentCanceled,
        };
        let _ = pending.reply.try_send(answer);
        ui.withdraw.borrow_mut().take();
        let next = ui.queue.borrow_mut().done();
        if let Some(next) = next {
            show(&ui, next);
        }
    });
}
