//! `apps.make`, `apps.change`, `apps.revert` and `apps.remove_made`: apps Pikko
//! made for the person.
//!
//! Arguments are strict: unknown fields are refused, and an app id is only ever
//! `[a-z0-9-]{3,40}`, so it can never be a path. Nothing the model writes runs
//! here: the files are scanned and saved, and the runtime's CSP does the rest.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use pikko_genapp::{Capability, Manifest, Store, StoreError, valid_id};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::generate::{AppGenerator, GenError, MAKE_NEEDS_CLOUD};
use crate::ipc::Where;
use crate::text::strip_control;
use crate::tool::{ActionPlan, Outcome, Registry, Tool, ToolError};
use crate::undo::{move_path, write_staged_list};

const MAX_NAME_CHARS: usize = 60;
const MAX_TEXT_CHARS: usize = 4000;
const UNSAFE_SENTENCE: &str = "I couldn't make a safe app from that. Nothing was saved.";

pub fn register(
    reg: &mut Registry,
    generator: Arc<dyn AppGenerator>,
    store: Arc<Store>,
    staging: PathBuf,
) {
    reg.register(Box::new(AppsMake {
        generator: generator.clone(),
        store: store.clone(),
    }));
    reg.register(Box::new(AppsChange {
        generator,
        store: store.clone(),
    }));
    reg.register(Box::new(AppsRevert {
        store: store.clone(),
    }));
    reg.register(Box::new(AppsRemoveMade { store, staging }));
}

fn bad(msg: &str) -> ToolError {
    ToolError::BadArgs(msg.into())
}

fn interrupted() -> ToolError {
    ToolError::Failed("The file work was interrupted.".into())
}

fn where_name(w: Where) -> &'static str {
    match w {
        Where::Device => "device",
        Where::Cloud => "cloud",
    }
}

fn gen_refusal(e: GenError) -> Outcome {
    Outcome::Refused {
        message: e.to_string(),
    }
}

fn store_failure(e: StoreError) -> Result<Outcome, ToolError> {
    match e {
        StoreError::Scan(_) => Ok(Outcome::Refused {
            message: UNSAFE_SENTENCE.into(),
        }),
        other => Err(ToolError::Failed(other.to_string())),
    }
}

/// Runs a store call off the async thread.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ToolError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| interrupted())
}

fn parse<T: for<'de> Deserialize<'de>>(args: &Value, what: &str) -> Result<T, ToolError> {
    serde_json::from_value(args.clone()).map_err(|_| bad(what))
}

fn check_id(id: &str) -> Result<(), ToolError> {
    if valid_id(id) {
        Ok(())
    } else {
        Err(bad("I can't find that app."))
    }
}

/// The name of an app that exists, or a plain refusal.
fn name_of(store: &Store, id: &str) -> Result<(String, u32), ToolError> {
    check_id(id)?;
    let current = store
        .current(id)
        .map_err(|_| bad("I can't find that app."))?;
    let m = store
        .manifest(id, current)
        .map_err(|_| bad("I can't find that app."))?;
    Ok((strip_control(&m.name, false), current))
}

fn check_name(name: &str) -> Result<String, ToolError> {
    let n = name.trim();
    let count = n.chars().count();
    if count == 0 || count > MAX_NAME_CHARS || n.chars().any(char::is_control) {
        return Err(bad("Give the app a name of up to 60 letters."));
    }
    Ok(n.to_string())
}

fn check_text(text: &str, what: &str) -> Result<(), ToolError> {
    let n = text.chars().count();
    if n == 0 || n > MAX_TEXT_CHARS {
        return Err(bad(what));
    }
    Ok(())
}

/// `Tip Calc` becomes `tip-calc`; always a valid id of at most 36 characters.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let mut s: String = out.trim_matches('-').chars().take(36).collect();
    s = s.trim_end_matches('-').to_string();
    if s.len() < 3 {
        format!("app-{s}").trim_end_matches('-').to_string()
    } else {
        s
    }
}

// -------------------------------------------------------------------- make

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MakeArgs {
    name: String,
    description: String,
}

fn parse_make(args: &Value) -> Result<(String, String), ToolError> {
    let a: MakeArgs = parse(args, "I need a name for the app and what it should do.")?;
    let name = check_name(&a.name)?;
    check_text(
        &a.description,
        "Tell me what the app should do in up to 4,000 characters.",
    )?;
    Ok((name, a.description))
}

pub struct AppsMake {
    generator: Arc<dyn AppGenerator>,
    store: Arc<Store>,
}

#[async_trait]
impl Tool for AppsMake {
    fn name(&self) -> &'static str {
        "apps.make"
    }
    fn action(&self) -> &'static str {
        "apps.make"
    }
    fn description(&self) -> &'static str {
        "Make a new small app from a name and a description, and add it to the person's Apps."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["name", "description"],
            "properties": {
                "name": {"type": "string", "minLength": 1, "maxLength": MAX_NAME_CHARS},
                "description": {"type": "string", "minLength": 1, "maxLength": MAX_TEXT_CHARS}
            }
        })
    }

    async fn plan(&self, args: &Value) -> Result<ActionPlan, ToolError> {
        let (name, _) = parse_make(args)?;
        if !self.generator.available().await {
            return Err(ToolError::Failed(MAKE_NEEDS_CLOUD.into()));
        }
        Ok(ActionPlan {
            action: "apps.make".into(),
            summary: format!("Make an app called “{name}”"),
            details: vec!["Adds a new app to your Apps".into()],
            needs_undo: true,
            approve_label: None,
        })
    }

    async fn apply(&self, _plan: &ActionPlan, args: &Value) -> Result<Outcome, ToolError> {
        let (name, description) = parse_make(args)?;
        let (files, place) = match self.generator.make(&name, &description).await {
            Ok(r) => r,
            Err(e) => return Ok(gen_refusal(e)),
        };
        let store = self.store.clone();
        let made_name = name.clone();
        let made = blocking(move || {
            let base = slug(&made_name);
            let id = (1..100)
                .map(|n| {
                    if n == 1 {
                        base.clone()
                    } else {
                        format!("{base}-{n}")
                    }
                })
                .find(|id| {
                    store
                        .app_dir(id)
                        .is_ok_and(|d| d.symlink_metadata().is_err())
                })
                .ok_or(StoreError::Exists)?;
            let m = Manifest {
                id: id.clone(),
                name: made_name.clone(),
                version: 1,
                entry: "index.html".into(),
                capabilities: vec![Capability::Data],
                icon_letter: made_name
                    .chars()
                    .find(|c| c.is_alphabetic())
                    .and_then(|c| c.to_uppercase().next())
                    .unwrap_or('A'),
            };
            store.create(&m, &files).map(|v| (id, v))
        })
        .await?;
        match made {
            Ok((id, version)) => Ok(Outcome::Done {
                message: format!("I made “{name}” and added it to your Apps."),
                result: Some(
                    json!({"id": id, "name": name, "version": version, "where": where_name(place)}),
                ),
            }),
            Err(e) => store_failure(e),
        }
    }
}

// ------------------------------------------------------------------ change

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeArgs {
    id: String,
    change: String,
}

fn parse_change(args: &Value) -> Result<ChangeArgs, ToolError> {
    let a: ChangeArgs = parse(args, "I need the app and what to change.")?;
    check_id(&a.id)?;
    check_text(
        &a.change,
        "Tell me what to change in up to 4,000 characters.",
    )?;
    Ok(a)
}

pub struct AppsChange {
    generator: Arc<dyn AppGenerator>,
    store: Arc<Store>,
}

#[async_trait]
impl Tool for AppsChange {
    fn name(&self) -> &'static str {
        "apps.change"
    }
    fn action(&self) -> &'static str {
        "apps.change"
    }
    fn description(&self) -> &'static str {
        "Change an app the person made. The old version is kept."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["id", "change"],
            "properties": {
                "id": {"type": "string", "pattern": "^[a-z0-9-]{3,40}$"},
                "change": {"type": "string", "minLength": 1, "maxLength": MAX_TEXT_CHARS}
            }
        })
    }

    async fn plan(&self, args: &Value) -> Result<ActionPlan, ToolError> {
        let a = parse_change(args)?;
        let store = self.store.clone();
        let id = a.id.clone();
        let (name, _) = blocking(move || name_of(&store, &id)).await??;
        if !self.generator.available().await {
            return Err(ToolError::Failed(MAKE_NEEDS_CLOUD.into()));
        }
        Ok(ActionPlan {
            action: "apps.change".into(),
            summary: format!("Change your app “{name}”"),
            details: vec![
                strip_control(&a.change.chars().take(200).collect::<String>(), false),
                "The old version is kept".into(),
            ],
            needs_undo: true,
            approve_label: None,
        })
    }

    async fn apply(&self, _plan: &ActionPlan, args: &Value) -> Result<Outcome, ToolError> {
        let a = parse_change(args)?;
        let store = self.store.clone();
        let id = a.id.clone();
        let (name, current, files) = blocking(move || -> Result<_, ToolError> {
            let (name, current) = name_of(&store, &id)?;
            let files = store
                .read_files(&id, current)
                .map_err(|_| bad("I can't find that app."))?;
            Ok((name, current, files))
        })
        .await??;
        let (new_files, place) = match self.generator.change(&name, &files, &a.change).await {
            Ok(r) => r,
            Err(e) => return Ok(gen_refusal(e)),
        };
        let store = self.store.clone();
        let id = a.id.clone();
        match blocking(move || store.add_version(&id, &new_files)).await? {
            Ok(version) => Ok(Outcome::Done {
                message: format!("I changed “{name}”. The old version is kept."),
                result: Some(
                    json!({"id": a.id, "version": version, "previous": current, "where": where_name(place)}),
                ),
            }),
            Err(e) => store_failure(e),
        }
    }
}

// ------------------------------------------------------------------ revert

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevertArgs {
    id: String,
    to: u32,
}

pub struct AppsRevert {
    store: Arc<Store>,
}

impl AppsRevert {
    fn check(&self, args: &Value) -> Result<(RevertArgs, String, u32), ToolError> {
        let a: RevertArgs = parse(args, "I need the app and the version to go back to.")?;
        let (name, current) = name_of(&self.store, &a.id)?;
        let has = self.store.versions(&a.id).is_ok_and(|v| v.contains(&a.to));
        if !has {
            return Err(bad("That app doesn't have that version."));
        }
        Ok((a, name, current))
    }
}

#[async_trait]
impl Tool for AppsRevert {
    fn name(&self) -> &'static str {
        "apps.revert"
    }
    fn action(&self) -> &'static str {
        "apps.revert"
    }
    fn description(&self) -> &'static str {
        "Go back to an earlier version of an app the person made. Every version is kept."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["id", "to"],
            "properties": {
                "id": {"type": "string", "pattern": "^[a-z0-9-]{3,40}$"},
                "to": {"type": "integer", "minimum": 1}
            }
        })
    }

    async fn plan(&self, args: &Value) -> Result<ActionPlan, ToolError> {
        let (a, name, _) = self.check(args)?;
        Ok(ActionPlan {
            action: "apps.revert".into(),
            summary: format!("Go back to version {} of “{name}”", a.to),
            details: vec![],
            // The version is kept either way; no restore point is needed first.
            needs_undo: false,
            approve_label: None,
        })
    }

    async fn apply(&self, _plan: &ActionPlan, args: &Value) -> Result<Outcome, ToolError> {
        let (a, name, current) = self.check(args)?;
        if a.to == current {
            return Ok(Outcome::Done {
                message: format!("“{name}” is already on that version."),
                result: None,
            });
        }
        let store = self.store.clone();
        let id = a.id.clone();
        let to = a.to;
        blocking(move || store.revert(&id, to))
            .await?
            .map_err(|e| ToolError::Failed(e.to_string()))?;
        Ok(Outcome::Done {
            message: format!("“{name}” is back to version {}.", a.to),
            result: Some(json!({"id": a.id, "version": a.to, "previous": current})),
        })
    }
}

// ------------------------------------------------------------- remove_made

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveArgs {
    id: String,
}

pub struct AppsRemoveMade {
    store: Arc<Store>,
    staging: PathBuf,
}

impl AppsRemoveMade {
    fn check(&self, args: &Value) -> Result<(String, String), ToolError> {
        let a: RemoveArgs = parse(args, "I need to know which app to remove.")?;
        let (name, _) = name_of(&self.store, &a.id)?;
        Ok((a.id, name))
    }
}

#[async_trait]
impl Tool for AppsRemoveMade {
    fn name(&self) -> &'static str {
        "apps.remove_made"
    }
    fn action(&self) -> &'static str {
        "apps.remove_made"
    }
    fn description(&self) -> &'static str {
        "Remove an app the person made, with its saved data. Undo puts it back."
    }
    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["id"],
            "properties": {"id": {"type": "string", "pattern": "^[a-z0-9-]{3,40}$"}}
        })
    }

    async fn plan(&self, args: &Value) -> Result<ActionPlan, ToolError> {
        let (_, name) = self.check(args)?;
        Ok(ActionPlan {
            action: "apps.remove_made".into(),
            summary: format!("Remove your app “{name}”"),
            details: vec![
                "Its saved data goes with it".into(),
                "You can undo this".into(),
            ],
            needs_undo: true,
            approve_label: None,
        })
    }

    async fn apply(&self, plan: &ActionPlan, args: &Value) -> Result<Outcome, ToolError> {
        let (id, name) = self.check(args)?;
        let store = self.store.clone();
        let restore_point = Uuid::new_v4().simple().to_string();
        let dir = self.staging.join(&restore_point);
        let summary = plan.summary.clone();
        let moved = blocking(move || -> Result<(), ToolError> {
            let app = store
                .app_dir(&id)
                .map_err(|e| ToolError::Failed(e.to_string()))?;
            let mut staged = vec![(app.clone(), dir.join("0"))];
            move_path(&app, &dir.join("0")).map_err(|e| ToolError::Failed(e.to_string()))?;
            // Only a launcher that is ours moves; anything else stays where it is.
            if let Some(launcher) = store.launcher_path(&id) {
                let to = dir.join("1");
                if let Err(e) = move_path(&launcher, &to) {
                    let _ = move_path(&dir.join("0"), &app);
                    return Err(ToolError::Failed(e.to_string()));
                }
                staged.push((launcher, to));
            }
            // So Undo still works after a restart.
            write_staged_list(&dir, &summary, &staged)
                .map_err(|e| ToolError::Failed(e.to_string()))?;
            Ok(())
        })
        .await?;
        moved?;
        Ok(Outcome::Done {
            message: format!("I removed “{name}”. You can undo this."),
            result: Some(json!({"id": args["id"], "restore_point": restore_point})),
        })
    }
}
