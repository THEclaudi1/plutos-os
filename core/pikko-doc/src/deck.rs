use crate::doc::{AssetId, Run};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    Pikko,
    Plain,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Layout {
    Title,
    TitleBody,
    TwoColumn,
    Section,
    Picture,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slide {
    pub layout: Layout,
    pub title: Vec<Run>,
    #[serde(default)]
    pub body: Vec<Vec<Run>>,
    #[serde(default)]
    pub right: Vec<Vec<Run>>,
    #[serde(default)]
    pub image: Option<AssetId>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deck {
    pub format_version: u32,
    pub title: String,
    pub theme: Theme,
    pub slides: Vec<Slide>,
}
