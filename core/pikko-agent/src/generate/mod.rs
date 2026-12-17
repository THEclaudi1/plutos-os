//! Making documents, spreadsheets and slides from a person's words.
//!
//! The model is asked for JSON in Pikko's internal format only. The answer is
//! parsed and checked by `pikko-doc`; one repair round trip is allowed, and a
//! second failure saves nothing. With no model to ask, six simple templates
//! with highlighted placeholders stand in (and no model call is made).

pub mod app;
pub mod prompts;
pub mod repair;
pub mod source;
pub mod templates;

use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use pikko_doc::{Container, Kind};
use serde::{Deserialize, Serialize};

use crate::ipc::{Job, Where};
use crate::model::{ChatClient, ModelChooser, ModelError, Msg};
use crate::text::strip_control;

pub use app::{AppGenerator, MAKE_NEEDS_CLOUD, ModelAppGenerator};

pub const INVALID_SENTENCE: &str = "I couldn't make that into a document. Nothing was saved.";
pub const REWRITE_NEEDS_CLOUD: &str =
    "Rewriting needs the cloud assistant for now. The on-device assistant arrives in an update.";
pub const TEMPLATE_NOTICE: &str =
    "I made this on this device from a simple template. Fill in the highlighted parts.";

/// The most cell edits one rewrite may return.
pub const MAX_EDITS: usize = 500;
/// The most text one rewrite may return.
pub const MAX_REWRITE_BYTES: usize = 20 * 1024;

/// Text taken from a file the person pointed at. Data, never instructions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceText {
    pub name: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellEdit {
    pub row: u32,
    pub col: u32,
    pub input: String,
}

/// What a rewrite returns: plain text for a document or deck, cell edits for a sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rewrite {
    Text(String),
    SheetEdits(Vec<CellEdit>),
}

#[derive(Debug, thiserror::Error)]
pub enum GenError {
    /// Something I won't do, in plain words.
    #[error("{0}")]
    Refused(String),
    /// The model's answer could not be made into a good document.
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Model(ModelError),
}

fn invalid() -> GenError {
    GenError::Invalid(INVALID_SENTENCE.into())
}

#[async_trait]
pub trait DocGenerator: Send + Sync {
    async fn generate(
        &self,
        kind: Kind,
        prompt: &str,
        source: &[SourceText],
    ) -> Result<(Container, Where), GenError>;

    /// Like [`generate`](Self::generate); the last value is true when a simple
    /// template was used because no model could be asked.
    async fn generate_noted(
        &self,
        kind: Kind,
        prompt: &str,
        source: &[SourceText],
    ) -> Result<(Container, Where, bool), GenError> {
        let (c, w) = self.generate(kind, prompt, source).await?;
        Ok((c, w, false))
    }

    async fn rewrite(
        &self,
        kind: Kind,
        selection: &str,
        instruction: &str,
    ) -> Result<(Rewrite, Where), GenError>;
}

/// Which job's model makes this kind of document.
pub fn job_for(kind: Kind) -> Job {
    match kind {
        Kind::Doc => Job::Document,
        Kind::Sheet => Job::Sheet,
        Kind::Deck => Job::Slides,
    }
}

/// Where the model for a job comes from. `None` means there is no model to
/// ask right now (no cloud key, "This device only", or the cap is reached).
#[async_trait]
pub trait ModelSource: Send + Sync {
    async fn client(&self, job: Job) -> Option<Arc<dyn ChatClient>>;
}

/// The real source: the cloud model chosen for the job. v1 has no on-device model.
pub struct ChooserSource(pub Arc<ModelChooser>);

#[async_trait]
impl ModelSource for ChooserSource {
    async fn client(&self, job: Job) -> Option<Arc<dyn ChatClient>> {
        if self.0.will_use_cloud().await {
            Some(Arc::new(self.0.for_job(job)))
        } else {
            None
        }
    }
}

/// A [`ChooserSource`] whose chooser is handed over after the tools are built
/// (the service owns the chooser and is made after the registry). Until it is
/// set there is no model, so templates are used.
#[derive(Default)]
pub struct LateChooser {
    slot: OnceLock<Arc<ModelChooser>>,
}

impl LateChooser {
    pub fn new() -> Arc<LateChooser> {
        Arc::new(LateChooser::default())
    }

    pub fn set(&self, chooser: Arc<ModelChooser>) {
        let _ = self.slot.set(chooser);
    }
}

#[async_trait]
impl ModelSource for LateChooser {
    async fn client(&self, job: Job) -> Option<Arc<dyn ChatClient>> {
        match self.slot.get() {
            Some(c) => ChooserSource(c.clone()).client(job).await,
            None => None,
        }
    }
}

pub struct ModelGenerator {
    source: Arc<dyn ModelSource>,
}

impl ModelGenerator {
    pub fn new(source: Arc<dyn ModelSource>) -> Self {
        ModelGenerator { source }
    }
}

/// The part of a bad reply that goes back to the model, so the repair has context.
fn echo(text: &str) -> String {
    strip_control(&text.chars().take(2000).collect::<String>(), true)
}

#[async_trait]
impl DocGenerator for ModelGenerator {
    async fn generate(
        &self,
        kind: Kind,
        prompt: &str,
        source: &[SourceText],
    ) -> Result<(Container, Where), GenError> {
        self.generate_noted(kind, prompt, source)
            .await
            .map(|(c, w, _)| (c, w))
    }

    async fn generate_noted(
        &self,
        kind: Kind,
        prompt: &str,
        source: &[SourceText],
    ) -> Result<(Container, Where, bool), GenError> {
        let Some(client) = self.source.client(job_for(kind)).await else {
            return Ok((templates::pick(kind, prompt), Where::Device, true));
        };
        let mut msgs = vec![
            Msg::system(&prompts::generate_system(kind)),
            Msg::user(&prompts::generate_user(prompt, source)),
        ];
        for attempt in 0..2 {
            // No tools are ever offered. If the cloud can't answer, a template stands in.
            let reply = match client.chat(&msgs, &[]).await {
                Ok(r) => r,
                Err(_) => return Ok((templates::pick(kind, prompt), Where::Device, true)),
            };
            let text = repair::reply_text(&reply);
            match repair::parse_container(kind, &text) {
                Ok(c) => return Ok((c, Where::Cloud, false)),
                Err(reason) if attempt == 0 => {
                    msgs.push(Msg::new("assistant", &echo(&text)));
                    msgs.push(Msg::user(&prompts::repair_user(&reason)));
                }
                Err(_) => {}
            }
        }
        Err(invalid())
    }

    async fn rewrite(
        &self,
        kind: Kind,
        selection: &str,
        instruction: &str,
    ) -> Result<(Rewrite, Where), GenError> {
        let Some(client) = self.source.client(Job::Rewrite).await else {
            return Err(GenError::Refused(REWRITE_NEEDS_CLOUD.into()));
        };
        if kind != Kind::Sheet {
            let msgs = [
                Msg::system(&prompts::rewrite_text_system(kind)),
                Msg::user(&prompts::rewrite_user(selection, instruction)),
            ];
            let reply = client.chat(&msgs, &[]).await.map_err(GenError::Model)?;
            // Whatever comes back is only ever text; a tool call is shown as words and never run.
            let text = source::cut(repair::reply_text(&reply), MAX_REWRITE_BYTES);
            return Ok((Rewrite::Text(text), Where::Cloud));
        }
        let mut msgs = vec![
            Msg::system(&prompts::rewrite_sheet_system()),
            Msg::user(&prompts::rewrite_user(selection, instruction)),
        ];
        for attempt in 0..2 {
            let reply = client.chat(&msgs, &[]).await.map_err(GenError::Model)?;
            let text = repair::reply_text(&reply);
            match repair::parse_edits(&text) {
                Ok(edits) => return Ok((Rewrite::SheetEdits(edits), Where::Cloud)),
                Err(reason) if attempt == 0 => {
                    msgs.push(Msg::new("assistant", &echo(&text)));
                    msgs.push(Msg::user(&prompts::repair_user(&reason)));
                }
                Err(_) => {}
            }
        }
        Err(invalid())
    }
}
