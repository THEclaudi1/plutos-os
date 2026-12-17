//! `com.canonical.dbusmenu`, the menu a tray icon publishes: the layout
//! read into plain nodes ([`node_from_value`]; the rules that turn them
//! into rows are `pikko_shell_core::background::menu_rows`) and the one
//! thing the shell sends back, a "clicked" for an item.
//!
//! The layout is outside data. It is read to a fixed depth and a fixed
//! number of nodes ([`MAX_NODES`]); anything of another shape is skipped,
//! never trusted.

use std::collections::HashMap;

use pikko_shell_core::background::{MAX_MENU_DEPTH, Prop, RawMenuNode};
use zbus::Connection;
use zbus::{OwnedVariant as OwnedValue, Variant as Value};

/// Most nodes read from one layout, hidden ones and deep ones included.
pub const MAX_NODES: usize = 256;
/// The depth read: one level past what is shown, so a submenu's own
/// children are known to exist.
const READ_DEPTH: u8 = MAX_MENU_DEPTH + 2;
/// The properties asked for (the rest are not looked at).
const PROPS: &[&str] = &[
    "label",
    "enabled",
    "visible",
    "type",
    "toggle-type",
    "toggle-state",
];

#[zbus::proxy(interface = "com.canonical.dbusmenu")]
trait DbusMenu {
    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: &[&str],
    ) -> zbus::Result<(u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>))>;
    fn about_to_show(&self, id: i32) -> zbus::Result<bool>;
    fn event(&self, id: i32, event_id: &str, data: &Value<'_>, timestamp: u32) -> zbus::Result<()>;
}

/// A property's value, when it is one of the kinds the rules read.
fn prop(v: &Value<'_>) -> Option<Prop> {
    Some(match v {
        Value::Str(s) => Prop::Str(s.as_str().to_owned()),
        Value::Bool(b) => Prop::Bool(*b),
        Value::I32(i) => Prop::Int(i64::from(*i)),
        Value::U32(i) => Prop::Int(i64::from(*i)),
        Value::I64(i) => Prop::Int(*i),
        Value::I16(i) => Prop::Int(i64::from(*i)),
        Value::U16(i) => Prop::Int(i64::from(*i)),
        Value::U8(i) => Prop::Int(i64::from(*i)),
        // A property wrapped in a variant of its own.
        Value::Variant(inner) => return prop(inner),
        _ => return None,
    })
}

/// One node from its three parts. `budget` counts the nodes still allowed.
fn node_from_parts(
    id: i32,
    props: &HashMap<String, OwnedValue>,
    children: &[OwnedValue],
    depth: u8,
    budget: &mut usize,
) -> RawMenuNode {
    let props = props
        .iter()
        .filter(|(k, _)| PROPS.contains(&k.as_str()))
        .filter_map(|(k, v)| Some((k.clone(), prop(v)?)))
        .collect();
    let mut kids = Vec::new();
    if depth < READ_DEPTH {
        for c in children {
            if *budget == 0 {
                break;
            }
            if let Some(n) = node_from_value(c, depth + 1, budget) {
                kids.push(n);
            }
        }
    }
    RawMenuNode {
        id,
        props,
        children: kids,
    }
}

/// A child of a layout: a variant holding `(ia{sv}av)`. Anything else is
/// `None`.
pub fn node_from_value(v: &Value<'_>, depth: u8, budget: &mut usize) -> Option<RawMenuNode> {
    if *budget == 0 {
        return None;
    }
    *budget -= 1;
    let v = match v {
        Value::Variant(inner) => inner.as_ref(),
        other => other,
    };
    let Value::Structure(s) = v else { return None };
    let [Value::I32(id), Value::Dict(dict), Value::Array(kids)] = s.fields() else {
        return None;
    };
    let props: HashMap<String, OwnedValue> = dict
        .iter()
        .filter_map(|(k, v)| {
            let Value::Str(k) = k else { return None };
            let v = match v {
                Value::Variant(inner) => inner.as_ref(),
                other => other,
            };
            Some((k.as_str().to_owned(), OwnedValue::try_from(v).ok()?))
        })
        .collect();
    let kids: Vec<OwnedValue> = kids
        .iter()
        .filter_map(|k| OwnedValue::try_from(k).ok())
        .collect();
    Some(node_from_parts(*id, &props, &kids, depth, budget))
}

/// The menu at (`bus`, `path`) as plain nodes, after asking the app to
/// prepare it. `None` when it can't be read.
pub async fn read_layout(conn: &Connection, bus: &str, path: &str) -> Option<RawMenuNode> {
    let proxy = proxy(conn, bus, path).await?;
    // Apps build lazily; a refusal changes nothing.
    let _ = proxy.about_to_show(0).await;
    let (_, (id, props, kids)) = proxy.get_layout(0, -1, PROPS).await.ok()?;
    let mut budget = MAX_NODES;
    Some(node_from_parts(id, &props, &kids, 0, &mut budget))
}

/// Sends the app a "clicked" for item `id`.
pub async fn click(conn: &Connection, bus: &str, path: &str, id: i32) -> zbus::Result<()> {
    let proxy = proxy(conn, bus, path)
        .await
        .ok_or_else(|| zbus::Error::Failure("no menu".into()))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as u32);
    proxy.event(id, "clicked", &Value::from(0i32), stamp).await
}

async fn proxy(conn: &Connection, bus: &str, path: &str) -> Option<DbusMenuProxy<'static>> {
    DbusMenuProxy::builder(conn)
        .destination(bus.to_owned())
        .path(path.to_owned())
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A layout node as the bus sends it: `(ia{sv}av)`.
    fn node(
        id: i32,
        props: &[(&str, Value<'static>)],
        kids: Vec<Value<'static>>,
    ) -> Value<'static> {
        let props: HashMap<String, Value<'static>> = props
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect();
        Value::new((id, props, kids))
    }

    fn s(v: &str) -> Value<'static> {
        Value::from(v.to_owned())
    }

    #[test]
    fn a_layout_is_read_into_nodes() {
        let tree = node(
            0,
            &[],
            vec![
                node(
                    1,
                    &[("label", s("_Open")), ("enabled", Value::from(true))],
                    vec![],
                ),
                node(2, &[("type", s("separator"))], vec![]),
                node(
                    3,
                    &[("label", s("More")), ("secret", s("dropped"))],
                    vec![node(
                        4,
                        &[("label", s("Inner")), ("toggle-state", Value::from(1i32))],
                        vec![],
                    )],
                ),
            ],
        );
        let mut budget = MAX_NODES;
        let root = node_from_value(&tree, 0, &mut budget).unwrap();
        assert_eq!(root.children.len(), 3);
        assert_eq!(
            root.children[0].props.get("label"),
            Some(&Prop::Str("_Open".into()))
        );
        assert_eq!(
            root.children[0].props.get("enabled"),
            Some(&Prop::Bool(true))
        );
        // Properties that aren't asked for are not kept.
        assert!(!root.children[2].props.contains_key("secret"));
        assert_eq!(root.children[2].children[0].id, 4);
        assert_eq!(
            root.children[2].children[0].props.get("toggle-state"),
            Some(&Prop::Int(1))
        );
        assert_eq!(budget, MAX_NODES - 5);
    }

    #[test]
    fn a_node_of_another_shape_is_skipped() {
        let mut budget = MAX_NODES;
        assert!(node_from_value(&s("not a node"), 0, &mut budget).is_none());
        assert!(node_from_value(&Value::from(7i32), 0, &mut budget).is_none());
        // A struct with the wrong fields.
        let odd = Value::new((1i32, "x"));
        assert!(node_from_value(&odd, 0, &mut budget).is_none());
    }

    #[test]
    fn nodes_and_depth_are_capped() {
        // A chain far deeper than is read.
        let mut deep = node(999, &[], vec![]);
        for i in (0..50).rev() {
            deep = node(i, &[], vec![deep]);
        }
        let mut budget = MAX_NODES;
        let root = node_from_value(&deep, 0, &mut budget).unwrap();
        let mut depth = 0;
        let mut at = &root;
        while let Some(next) = at.children.first() {
            depth += 1;
            at = next;
        }
        assert!(depth <= usize::from(READ_DEPTH) + 1, "{depth}");
        // A wide one far wider than allowed.
        let wide = node(0, &[], (1..2000).map(|i| node(i, &[], vec![])).collect());
        let mut budget = MAX_NODES;
        let root = node_from_value(&wide, 0, &mut budget).unwrap();
        assert!(root.children.len() < MAX_NODES);
        assert_eq!(budget, 0);
    }
}
