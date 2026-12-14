//! Windows program to Linux mapping, from `data/programs.toml`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Program {
    pub name: String,
    pub publisher: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mapping {
    BuiltIn(String),
    Flatpak { id: String, name: String },
    Web { url_name: String },
    KeepWindows { reason: String },
}

const TABLE: &str = include_str!("../data/programs.toml");

#[derive(Deserialize)]
struct Table {
    entry: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    /// Lower-case fragments; a program matches when its name contains any.
    r#match: Vec<String>,
    maps: Vec<Map>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Map {
    Builtin { name: String },
    Flatpak { id: String, name: String },
    Web { url_name: String },
    Keep { reason: String },
}

impl Map {
    fn to_mapping(&self) -> Mapping {
        match self {
            Map::Builtin { name } => Mapping::BuiltIn(name.clone()),
            Map::Flatpak { id, name } => Mapping::Flatpak {
                id: id.clone(),
                name: name.clone(),
            },
            Map::Web { url_name } => Mapping::Web {
                url_name: url_name.clone(),
            },
            Map::Keep { reason } => Mapping::KeepWindows {
                reason: reason.clone(),
            },
        }
    }
}

fn table() -> Table {
    toml::from_str(TABLE).expect("data/programs.toml is checked by a test and must parse")
}

/// One row per mapping. A program with no entry is listed with `KeepWindows`,
/// never dropped.
pub fn map_programs(programs: &[Program]) -> Vec<(Program, Mapping)> {
    let table = table();
    let mut out = Vec::new();
    for p in programs {
        let name = p.name.to_lowercase();
        let hit = table
            .entry
            .iter()
            .find(|e| e.r#match.iter().any(|m| name.contains(m.as_str())));
        match hit {
            Some(e) => out.extend(e.maps.iter().map(|m| (p.clone(), m.to_mapping()))),
            None => out.push((
                p.clone(),
                Mapping::KeepWindows {
                    reason: "No Linux version found: keep Windows beside it".into(),
                },
            )),
        }
    }
    out
}

#[derive(Debug, PartialEq, Eq)]
pub struct TableProblem(pub String);

/// Problems in the shipped table: empty fields, malformed Flatpak ids, repeats.
pub fn table_problems() -> Vec<TableProblem> {
    let mut bad = Vec::new();
    let table = match toml::from_str::<Table>(TABLE) {
        Ok(t) => t,
        Err(e) => return vec![TableProblem(format!("does not parse: {e}"))],
    };
    let mut seen: Vec<&str> = Vec::new();
    for (i, e) in table.entry.iter().enumerate() {
        if e.r#match.is_empty()
            || e.r#match
                .iter()
                .any(|m| m.trim().is_empty() || *m != m.to_lowercase())
        {
            bad.push(TableProblem(format!(
                "entry {i}: empty or non-lower-case match"
            )));
        }
        for m in &e.r#match {
            if seen.contains(&m.as_str()) {
                bad.push(TableProblem(format!("entry {i}: match '{m}' repeated")));
            }
            seen.push(m);
        }
        if e.maps.is_empty() {
            bad.push(TableProblem(format!("entry {i}: no mapping")));
        }
        for m in &e.maps {
            match m {
                Map::Flatpak { id, name } => {
                    let ok_id = id.split('.').count() >= 3
                        && id.split('.').all(|s| !s.is_empty())
                        && id
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-');
                    if !ok_id || name.trim().is_empty() {
                        bad.push(TableProblem(format!(
                            "entry {i}: bad Flatpak '{id}' / '{name}'"
                        )));
                    }
                }
                Map::Builtin { name } | Map::Web { url_name: name } if name.trim().is_empty() => {
                    bad.push(TableProblem(format!("entry {i}: empty name")))
                }
                Map::Keep { reason } if reason.trim().is_empty() => {
                    bad.push(TableProblem(format!("entry {i}: empty reason")))
                }
                _ => {}
            }
        }
    }
    bad
}
