//! This process's logind session and its `LockedHint`.

use futures_util::{Stream, StreamExt};
use zbus::OwnedObjectPath;
use zbus::{Connection, proxy};

#[proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
pub(crate) trait Manager {
    fn get_session(&self, id: &str) -> zbus::Result<OwnedObjectPath>;
    fn get_user(&self, uid: u32) -> zbus::Result<OwnedObjectPath>;
    fn activate_session(&self, id: &str) -> zbus::Result<()>;
    fn list_sessions(&self) -> zbus::Result<Vec<(String, u32, String, String, OwnedObjectPath)>>;
}

#[proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1"
)]
pub(crate) trait Session {
    fn set_locked_hint(&self, locked: bool) -> zbus::Result<()>;
    #[zbus(property)]
    fn locked_hint(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn user(&self) -> zbus::Result<(u32, OwnedObjectPath)>;
    #[zbus(property)]
    fn remote(&self) -> zbus::Result<bool>;
}

#[proxy(
    interface = "org.freedesktop.login1.User",
    default_service = "org.freedesktop.login1"
)]
trait User {
    #[zbus(property)]
    fn display(&self) -> zbus::Result<(String, OwnedObjectPath)>;
}

/// A logind session: its id and its exact object path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRef {
    pub id: String,
    pub path: OwnedObjectPath,
}

pub(crate) async fn session_proxy<'a>(
    conn: &Connection,
    r: &'a SessionRef,
) -> zbus::Result<SessionProxy<'a>> {
    // No property cache: LockedHint, User and Remote are always read fresh.
    SessionProxy::builder(conn)
        .path(r.path.as_str())
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
}

fn refuse(msg: String) -> zbus::Error {
    zbus::Error::Failure(msg)
}

/// The caller's own session: `$XDG_SESSION_ID`, else the `Display` session of
/// `Manager.GetUser(getuid())`; then `Manager.GetSession(id)` for the path.
/// An error unless that session belongs to this uid and is not remote.
pub async fn own_session(conn: &Connection) -> zbus::Result<SessionRef> {
    let env = std::env::var("XDG_SESSION_ID").ok();
    own_session_with(conn, env.as_deref()).await
}

/// [`own_session`] with the environment value passed in.
pub async fn own_session_with(conn: &Connection, env_id: Option<&str>) -> zbus::Result<SessionRef> {
    let uid = getuid();
    let manager = ManagerProxy::new(conn).await?;
    let id = match env_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => id.to_string(),
        None => {
            let user_path = manager.get_user(uid).await?;
            let user = UserProxy::builder(conn)
                .path(user_path.as_str())
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()
                .await?;
            let (id, _) = user.display().await?;
            if id.is_empty() {
                return Err(refuse(format!("user {uid} has no display session")));
            }
            id
        }
    };
    let path = manager.get_session(&id).await?;
    let r = SessionRef { id, path };
    let s = session_proxy(conn, &r).await?;
    let (owner, _) = s.user().await?;
    if owner != uid {
        return Err(refuse(format!("session {} is not this user's", r.id)));
    }
    if s.remote().await? {
        return Err(refuse(format!("session {} is remote", r.id)));
    }
    Ok(r)
}

pub(crate) fn getuid() -> u32 {
    rustix::process::getuid().as_raw()
}

/// Sets or clears the session's `LockedHint`, on exactly that session's path.
pub async fn set_locked_hint(conn: &Connection, r: &SessionRef, on: bool) -> zbus::Result<()> {
    session_proxy(conn, r).await?.set_locked_hint(on).await
}

pub async fn locked_hint(conn: &Connection, r: &SessionRef) -> zbus::Result<bool> {
    session_proxy(conn, r).await?.locked_hint().await
}

/// Every change of the session's `LockedHint`, from `PropertiesChanged`. The
/// stream ends when the connection or the subscription fails.
pub fn locked_hint_stream(conn: &Connection, r: &SessionRef) -> impl Stream<Item = bool> + use<> {
    let conn = conn.clone();
    let path = r.path.clone();
    futures_util::stream::once(async move {
        let props = zbus::fdo::PropertiesProxy::builder(&conn)
            .destination("org.freedesktop.login1")
            .path(path.as_str())
            .build()
            .await?;
        props.receive_properties_changed().await
    })
    .filter_map(|r: zbus::Result<_>| async move { r.ok() })
    .flatten()
    .filter_map(|sig| async move {
        let args = sig.args().ok()?;
        if args.interface_name().as_str() != "org.freedesktop.login1.Session" {
            return None;
        }
        let v = args.changed_properties().get("LockedHint")?;
        bool::try_from(v).ok()
    })
}
