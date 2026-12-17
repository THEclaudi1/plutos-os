//! Keyboard layout list from xkeyboard-config's evdev.xml, and the GNOME input-sources string.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub name: String,
    pub description: String,
    pub variants: Vec<Variant>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Xkb(String),
    Ibus(String),
}

fn item(node: roxmltree::Node) -> Option<(String, String)> {
    let ci = node.children().find(|c| c.has_tag_name("configItem"))?;
    let text = |tag: &str| {
        ci.children()
            .find(|c| c.has_tag_name(tag))
            .and_then(|c| c.text())
            .map(|t| t.trim().to_string())
    };
    Some((text("name")?, text("description").unwrap_or_default()))
}

/// Malformed XML yields an empty list.
pub fn layouts(evdev_xml: &str) -> Vec<Layout> {
    let Ok(doc) = roxmltree::Document::parse_with_options(
        evdev_xml,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    ) else {
        return Vec::new();
    };
    let Some(list) = doc.descendants().find(|n| n.has_tag_name("layoutList")) else {
        return Vec::new();
    };
    list.children()
        .filter(|n| n.has_tag_name("layout"))
        .filter_map(|l| {
            let (name, description) = item(l)?;
            let variants = l
                .children()
                .find(|c| c.has_tag_name("variantList"))
                .map(|vl| {
                    vl.children()
                        .filter(|v| v.has_tag_name("variant"))
                        .filter_map(item)
                        .map(|(name, description)| Variant { name, description })
                        .collect()
                })
                .unwrap_or_default();
            Some(Layout {
                name,
                description,
                variants,
            })
        })
        .collect()
}

fn quote(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

/// The `org.gnome.desktop.input-sources sources` value. Empty prints as GVariant's typed empty array.
pub fn sources_to_gvariant(sources: &[Source]) -> String {
    if sources.is_empty() {
        return "@a(ss) []".into();
    }
    let parts: Vec<String> = sources
        .iter()
        .map(|s| match s {
            Source::Xkb(v) => format!("('xkb', '{}')", quote(v)),
            Source::Ibus(v) => format!("('ibus', '{}')", quote(v)),
        })
        .collect();
    format!("[{}]", parts.join(", "))
}
