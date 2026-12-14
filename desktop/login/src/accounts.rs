//! AccountsService's cached users.

use std::collections::HashMap;
use std::path::PathBuf;

use pikko_signin_core::users::AccountsUser;
use zbus::{Connection, proxy};
use zbus::{OwnedObjectPath, OwnedVariant};

#[proxy(
    interface = "org.freedesktop.Accounts",
    default_service = "org.freedesktop.Accounts",
    default_path = "/org/freedesktop/Accounts"
)]
trait Accounts {
    fn list_cached_users(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
}

fn user_from(props: &HashMap<String, OwnedVariant>) -> Option<AccountsUser> {
    let name = <&str>::try_from(props.get("UserName")?).ok()?.to_string();
    let uid = u32::try_from(u64::try_from(props.get("Uid")?).ok()?).ok()?;
    let real_name = props
        .get("RealName")
        .and_then(|v| <&str>::try_from(v).ok())
        .unwrap_or("")
        .to_string();
    let icon = props
        .get("IconFile")
        .and_then(|v| <&str>::try_from(v).ok())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let flag = |k: &str| {
        props
            .get(k)
            .and_then(|v| bool::try_from(v).ok())
            .unwrap_or(false)
    };
    Some(AccountsUser {
        uid,
        name,
        real_name,
        icon,
        locked: flag("Locked"),
        system: flag("SystemAccount"),
    })
}

async fn list_inner(conn: &Connection) -> zbus::Result<Vec<AccountsUser>> {
    let paths = AccountsProxy::new(conn).await?.list_cached_users().await?;
    let mut out = Vec::new();
    for p in paths {
        let props = zbus::fdo::PropertiesProxy::builder(conn)
            .destination("org.freedesktop.Accounts")
            .path(p.as_str())
            .build()
            .await?;
        // A user deleted between the two calls is skipped.
        let Ok(all) = props
            .get_all(zbus::names::InterfaceName::from_static_str_unchecked(
                "org.freedesktop.Accounts.User",
            ))
            .await
        else {
            continue;
        };
        if let Some(u) = user_from(&all) {
            out.push(u);
        }
    }
    Ok(out)
}

/// The cached users through `ListCachedUsers`; `None` when the service is
/// absent or errors, so `merge_users` falls back to `/etc/passwd`.
pub async fn list(conn: &Connection) -> Option<Vec<AccountsUser>> {
    list_inner(conn).await.ok()
}
