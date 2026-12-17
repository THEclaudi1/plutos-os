//! `org.pikkoos.Lock1` at `/org/pikkoos/Lock1` on the session bus: the
//! property `Covered` (true once the compositor says the session is locked
//! by us, false after unlock). The shell reads it.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{gio, glib};

pub const NAME: &str = "org.pikkoos.Lock1";
pub const PATH: &str = "/org/pikkoos/Lock1";
const INTERFACE: &str = "org.pikkoos.Lock1";

const XML: &str = r#"<node>
  <interface name="org.pikkoos.Lock1">
    <property name="Covered" type="b" access="read"/>
  </interface>
</node>"#;

pub fn register(
    conn: &gio::DBusConnection,
    covered: Rc<Cell<bool>>,
) -> Result<gio::RegistrationId, glib::Error> {
    let node = gio::DBusNodeInfo::for_xml(XML)?;
    let iface = node
        .lookup_interface(INTERFACE)
        .expect("the interface is in XML");
    conn.register_object(PATH, &iface)
        .property(move |_, _, _, _, _| covered.get().to_variant())
        .build()
}

/// Tells listeners `Covered` is now `covered`.
pub fn emit_covered(conn: &gio::DBusConnection, covered: bool) {
    let mut changed: HashMap<&str, glib::Variant> = HashMap::new();
    changed.insert("Covered", covered.to_variant());
    let invalidated: Vec<&str> = Vec::new();
    let params = (INTERFACE, changed, invalidated).to_variant();
    if let Err(e) = conn.emit_signal(
        None,
        PATH,
        "org.freedesktop.DBus.Properties",
        "PropertiesChanged",
        Some(&params),
    ) {
        eprintln!("pikko-lock: Covered change not announced: {e}");
    }
}
