//! Turning a model's reply into a checked document, and saying plainly what
//! was wrong so the one repair round trip can fix it.

use pikko_doc::Deck;
use pikko_doc::{
    Body, Container, Document, Kind, MAX_BODY_BYTES, Workbook, validate, validate_cell_input,
};
use serde::Deserialize;

use crate::model::Reply;

use super::{CellEdit, MAX_EDITS};

const MAX_CELL_ROW: u32 = 1_048_576;
const MAX_CELL_COL: u32 = 16_384;

/// The text of a reply. A tool call is not text we can use: it is never run.
pub fn reply_text(reply: &Reply) -> String {
    match reply {
        Reply::Text(t) => t.clone(),
        Reply::ToolCalls(calls) => calls
            .iter()
            .map(|c| format!("{}({})", c.tool, c.args))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// Removes a markdown fence around JSON, if the model added one.
pub(crate) fn unfence(text: &str) -> &str {
    let t = text.trim();
    if let Some(rest) = t.strip_prefix("```") {
        let rest = rest.split_once('\n').map_or("", |(_, r)| r);
        return rest
            .rsplit_once("```")
            .map_or(rest, |(body, _)| body)
            .trim();
    }
    t
}

fn short(e: impl std::fmt::Display) -> String {
    e.to_string().chars().take(300).collect()
}

/// Parses and validates a generated body. The error is plain words fit to send back to the model.
pub fn parse_container(kind: Kind, reply: &str) -> Result<Container, String> {
    if reply.len() > MAX_BODY_BYTES {
        return Err("The reply was far too big. Make it much shorter.".into());
    }
    let json = unfence(reply);
    let body = match kind {
        Kind::Doc => Body::Doc(
            serde_json::from_str::<Document>(json)
                .map_err(|e| format!("The JSON does not match the schema: {}", short(e)))?,
        ),
        Kind::Sheet => Body::Sheet(
            serde_json::from_str::<Workbook>(json)
                .map_err(|e| format!("The JSON does not match the schema: {}", short(e)))?,
        ),
        Kind::Deck => Body::Deck(
            serde_json::from_str::<Deck>(json)
                .map_err(|e| format!("The JSON does not match the schema: {}", short(e)))?,
        ),
    };
    let c = Container {
        kind,
        body,
        assets: Default::default(),
    };
    validate(&c).map_err(|e| e.to_string())?;
    Ok(c)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edits {
    edits: Vec<CellEdit>,
}

/// Parses and checks a set of cell edits.
pub fn parse_edits(reply: &str) -> Result<Vec<CellEdit>, String> {
    if reply.len() > MAX_BODY_BYTES {
        return Err("The reply was far too big. Make it much shorter.".into());
    }
    let parsed: Edits = serde_json::from_str(unfence(reply)).map_err(|e| {
        format!(
            "The JSON does not match {{\"edits\": [{{\"row\", \"col\", \"input\"}}]}}: {}",
            short(e)
        )
    })?;
    let edits = parsed.edits;
    if edits.is_empty() {
        return Err("There were no edits.".into());
    }
    if edits.len() > MAX_EDITS {
        return Err(format!(
            "There were {} edits; at most {MAX_EDITS} are allowed.",
            edits.len()
        ));
    }
    for e in &edits {
        if e.row >= MAX_CELL_ROW || e.col >= MAX_CELL_COL {
            return Err("An edit points outside the sheet.".into());
        }
        validate_cell_input(&e.input, &[]).map_err(|err| err.to_string())?;
    }
    Ok(edits)
}
