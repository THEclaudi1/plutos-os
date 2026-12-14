//! The laptop's lid, from UPower on the system bus (`LidIsPresent`,
//! `LidIsClosed` on `/org/freedesktop/UPower`): read when the shell starts
//! and again whenever UPower says something changed or comes back after a
//! restart. Closed while another screen is on, the shell turns the laptop's
//! own screen off (design 9.2.12: "lid closed with a monitor and power
//! keeps working"); opened, it comes back. Sleeping on lid close stays
//! logind's business.
//!
//! `OnBattery` (the idle timeouts depend on it) is followed the same way
//! ([`watch_on_battery`]).
//!
//! Read only: nothing here changes a setting.

use futures_util::StreamExt;
use zbus::Connection;
use zbus::proxy::CacheProperties;

use super::status::{Follow, changes, system_bus_loop};

const UPOWER: &str = "org.freedesktop.UPower";

#[zbus::proxy(
    interface = "org.freedesktop.UPower",
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower"
)]
trait UPower {
    #[zbus(property)]
    fn lid_is_present(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn lid_is_closed(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn on_battery(&self) -> zbus::Result<bool>;
}

/// Whether the lid is closed now: false without UPower or without a lid.
pub async fn lid_closed(conn: &Connection) -> bool {
    let Ok(up) = UPowerProxy::builder(conn)
        .cache_properties(CacheProperties::No)
        .build()
        .await
    else {
        return false;
    };
    up.lid_is_present().await.unwrap_or(false) && up.lid_is_closed().await.unwrap_or(false)
}

/// Calls `send` with whether the lid is closed now, then again each time
/// that changes, for as long as `send` returns true.
pub async fn watch_lid(send: impl Fn(bool) -> bool) {
    system_bus_loop("the lid", |conn| follow(conn, &send)).await;
}

async fn follow(conn: Connection, send: &impl Fn(bool) -> bool) -> Follow {
    let Ok(mut changed) = changes(&conn, UPOWER).await else {
        return Follow::Ended { started: false };
    };
    let mut last = lid_closed(&conn).await;
    if !send(last) {
        return Follow::Stop;
    }
    while changed.next().await.is_some() {
        let now = lid_closed(&conn).await;
        if now != last {
            last = now;
            if !send(now) {
                return Follow::Stop;
            }
        }
    }
    Follow::Ended { started: true }
}

/// Whether the computer runs on battery now: false without UPower.
pub async fn on_battery(conn: &Connection) -> bool {
    let Ok(up) = UPowerProxy::builder(conn)
        .cache_properties(CacheProperties::No)
        .build()
        .await
    else {
        return false;
    };
    up.on_battery().await.unwrap_or(false)
}

/// Calls `send` with whether the computer is on battery now, then again
/// each time that changes, for as long as `send` returns true.
pub async fn watch_on_battery(send: impl Fn(bool) -> bool) {
    system_bus_loop("the power source", |conn| follow_battery(conn, &send)).await;
}

async fn follow_battery(conn: Connection, send: &impl Fn(bool) -> bool) -> Follow {
    let Ok(mut changed) = changes(&conn, UPOWER).await else {
        return Follow::Ended { started: false };
    };
    let mut last = on_battery(&conn).await;
    if !send(last) {
        return Follow::Stop;
    }
    while changed.next().await.is_some() {
        let now = on_battery(&conn).await;
        if now != last {
            last = now;
            if !send(now) {
                return Follow::Stop;
            }
        }
    }
    Follow::Ended { started: true }
}
