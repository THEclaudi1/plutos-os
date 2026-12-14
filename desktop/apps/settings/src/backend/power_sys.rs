//! The production [`PowerPort`]: UPower's display device and
//! power-profiles-daemon on the system bus, and logind for the boot loader
//! entries and the restart. Every error becomes a plain sentence; what the
//! service said goes to the debug log only.

use async_trait::async_trait;
use zbus::OwnedVariant;
use zbus::proxy::CacheProperties;
use zbus::{Connection, Proxy};

use super::power::{PowerPort, RawBattery, RawProfiles};

const UPOWER: &str = "org.freedesktop.UPower";
const DISPLAY_DEVICE: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const I_DEVICE: &str = "org.freedesktop.UPower.Device";
/// UPower's `Type` of a battery.
const TYPE_BATTERY: u32 = 2;

const PPD: &str = "org.freedesktop.UPower.PowerProfiles";
const PPD_PATH: &str = "/org/freedesktop/UPower/PowerProfiles";

const LOGIND: &str = "org.freedesktop.login1";
const LOGIND_PATH: &str = "/org/freedesktop/login1";
const I_MANAGER: &str = "org.freedesktop.login1.Manager";

const FAILED: &str = "That didn't work. Try again.";
const NO_SERVICE: &str = "I can't reach the power service.";

fn blame(what: &str, e: impl std::fmt::Display) -> String {
    // For whoever debugs it; never shown.
    gio::glib::g_debug!("pikko-settings", "{what}: {e}");
    FAILED.to_owned()
}

pub struct SystemPower;

impl SystemPower {
    pub fn new() -> SystemPower {
        SystemPower
    }
}

impl Default for SystemPower {
    fn default() -> Self {
        Self::new()
    }
}

async fn proxy(
    conn: &Connection,
    dest: &'static str,
    path: &'static str,
    iface: &'static str,
) -> Result<Proxy<'static>, zbus::Error> {
    zbus::proxy::Builder::new(conn)
        .destination(dest)
        .path(path)
        .interface(iface)
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

async fn system() -> Result<Connection, String> {
    Connection::system().await.map_err(|e| {
        gio::glib::g_debug!("pikko-settings", "system bus: {e}");
        NO_SERVICE.to_owned()
    })
}

#[async_trait(?Send)]
impl PowerPort for SystemPower {
    async fn battery(&self) -> Result<Option<RawBattery>, String> {
        let conn = system().await?;
        let Ok(d) = proxy(&conn, UPOWER, DISPLAY_DEVICE, I_DEVICE).await else {
            return Ok(None);
        };
        let (Ok(kind), Ok(present)) = (
            d.get_property::<u32>("Type").await,
            d.get_property::<bool>("IsPresent").await,
        ) else {
            return Ok(None);
        };
        if kind != TYPE_BATTERY || !present {
            return Ok(None);
        }
        let (Ok(percentage), Ok(state)) = (
            d.get_property::<f64>("Percentage").await,
            d.get_property::<u32>("State").await,
        ) else {
            return Ok(None);
        };
        Ok(Some(RawBattery {
            percentage,
            state,
            energy_full: d.get_property::<f64>("EnergyFull").await.unwrap_or(0.0),
            energy_full_design: d
                .get_property::<f64>("EnergyFullDesign")
                .await
                .unwrap_or(0.0),
        }))
    }

    async fn profiles(&self) -> Result<Option<RawProfiles>, String> {
        let conn = system().await?;
        let Ok(p) = proxy(&conn, PPD, PPD_PATH, PPD).await else {
            return Ok(None);
        };
        let Ok(active) = p.get_property::<String>("ActiveProfile").await else {
            // No daemon on the bus: the rows are hidden, not an error.
            return Ok(None);
        };
        let listed = p
            .get_property::<Vec<std::collections::HashMap<String, OwnedVariant>>>("Profiles")
            .await
            .map_err(|e| blame("PowerProfiles.Profiles", e))?
            .into_iter()
            .filter_map(|m| {
                let v = m.get("Profile")?.try_clone().ok()?;
                String::try_from(v).ok()
            })
            .collect();
        Ok(Some(RawProfiles { active, listed }))
    }

    async fn boot_entries(&self) -> Result<Vec<String>, String> {
        let conn = system().await?;
        let m = proxy(&conn, LOGIND, LOGIND_PATH, I_MANAGER)
            .await
            .map_err(|e| blame("logind", e))?;
        // Absent on a logind that is too old to know boot entries: none.
        Ok(m.get_property::<Vec<String>>("BootLoaderEntries")
            .await
            .unwrap_or_default())
    }

    async fn set_profile(&self, name: &str) -> Result<(), String> {
        let conn = system().await?;
        let p = proxy(&conn, PPD, PPD_PATH, PPD)
            .await
            .map_err(|e| blame("PowerProfiles", e))?;
        p.set_property("ActiveProfile", name.to_owned())
            .await
            .map_err(|e| blame("PowerProfiles.ActiveProfile", e))
    }

    async fn reboot_into_entry(&self, entry: &str) -> Result<(), String> {
        let conn = system().await?;
        let m = proxy(&conn, LOGIND, LOGIND_PATH, I_MANAGER)
            .await
            .map_err(|e| blame("logind", e))?;
        m.call::<_, _, ()>("SetRebootToBootLoaderEntry", &(entry,))
            .await
            .map_err(|e| blame("SetRebootToBootLoaderEntry", e))?;
        // Interactive: polkit asks when something holds the restart up.
        match m.call::<_, _, ()>("Reboot", &(true,)).await {
            Ok(()) => Ok(()),
            Err(e) => {
                // Don't leave the next ordinary start going into Windows.
                let _ = m
                    .call::<_, _, ()>("SetRebootToBootLoaderEntry", &("",))
                    .await;
                Err(blame("Reboot", e))
            }
        }
    }
}
