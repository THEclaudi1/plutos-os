//! The program list from the bundle, written as `programs.json` for the first-run
//! page. Nothing is installed here. "Install" buttons are shown only once the
//! app store exists (`install_buttons`), and the page decides that.

use pikko_migrate::{Mapping, Program, map_programs};
use serde_json::{Value, json};
use std::path::Path;

fn row(p: &Program, m: &Mapping) -> Value {
    let (kind, detail) = match m {
        Mapping::BuiltIn(n) => ("built_in", json!({ "name": n })),
        Mapping::Flatpak { id, name } => ("flatpak", json!({ "id": id, "name": name })),
        Mapping::Web { url_name } => ("web", json!({ "name": url_name })),
        Mapping::KeepWindows { reason } => ("keep_windows", json!({ "reason": reason })),
    };
    json!({ "windows_name": p.name, "publisher": p.publisher, "kind": kind, "detail": detail })
}

pub fn programs_json(programs: &[Program], store_ready: bool) -> Value {
    let rows: Vec<Value> = map_programs(programs)
        .iter()
        .map(|(p, m)| row(p, m))
        .collect();
    json!({ "install_buttons": store_ready, "rows": rows })
}

pub fn write(dir: &Path, programs: &[Program], store_ready: bool) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let text = serde_json::to_string_pretty(&programs_json(programs, store_ready))
        .map_err(std::io::Error::other)?;
    crate::write_atomic(&dir.join("programs.json"), text.as_bytes())
}
