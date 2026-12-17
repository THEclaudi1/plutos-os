//! Settings' Language & region page: the language, the regional formats, the
//! keyboard layouts and the input methods (fcitx5). The page names a locale,
//! a layout or an input method by an id from the last reply; it never sends a
//! path or a command.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// An installed language or region, by its locale code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct LangChoice {
    /// The locale, such as `ta_IN.UTF-8`.
    pub code: String,
    /// The name in its own language ("தமிழ்"); a region adds its country code.
    pub endonym: String,
}

/// A number, an amount, a date and a time as the chosen region writes them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct LangFormats {
    pub number: String,
    pub money: String,
    pub date: String,
    pub time: String,
}

/// Where a keyboard source comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum LangSourceKind {
    /// A keyboard layout (`us`, `in+tam`).
    Xkb,
    /// An input method kept by the system; the page cannot set these.
    Ibus,
}

/// One keyboard source in the person's order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct LangSource {
    pub kind: LangSourceKind,
    /// The layout, with its variant after a `+`.
    pub id: String,
}

/// A layout the person can add.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct LayoutChoice {
    pub id: String,
    pub label: String,
}

/// An installed input method and whether it is on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct ImChoice {
    pub id: String,
    pub label: String,
    pub on: bool,
}

/// The reply to every `Lang*` call: the page as it now stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct LangInfoReply {
    /// Installed languages, each by its own name.
    pub languages: Vec<LangChoice>,
    /// The language now set (a locale code), or empty.
    pub language: String,
    /// Installed regions for dates, numbers and money.
    pub regions: Vec<LangChoice>,
    /// The region now set (a locale code).
    pub region: String,
    pub formats_preview: LangFormats,
    /// The keyboard layouts now set, in order.
    pub layouts: Vec<LangSource>,
    pub available_layouts: Vec<LayoutChoice>,
    pub ims: Vec<ImChoice>,
    pub fcitx5_installed: bool,
}
