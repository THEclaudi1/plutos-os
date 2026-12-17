//! A static check of generated files. It refuses anything that reaches out
//! (the network, other pages, dynamic code). The runtime's CSP blocks all of it
//! anyway; this only stops such an app being saved at all.

use std::sync::OnceLock;

use regex::Regex;

use crate::{Files, MAX_TOTAL_BYTES};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScanError {
    #[error("That app is bigger than 1 MB.")]
    TooBig,
    #[error("That app tried to {0}, which apps can't do.")]
    Refused(&'static str),
}

/// (what it would do, pattern). All case-insensitive.
const RULES: &[(&str, &str)] = &[
    (
        "load a script from somewhere else",
        r"<\s*script[^>]*\bsrc\s*=",
    ),
    (
        "load something from the web",
        r#"<\s*link[^>]*\bhref\s*=\s*["']?\s*(?:https?:|//)"#,
    ),
    ("embed another page", r"<\s*iframe"),
    (
        "send a form to the web",
        r#"<\s*form[^>]*\baction\s*=\s*["']?\s*(?:https?:|//)"#,
    ),
    ("use the network (fetch)", r"\bfetch\s*\("),
    ("use the network (XMLHttpRequest)", r"XMLHttpRequest"),
    ("use the network (WebSocket)", r"WebSocket"),
    ("use the network (EventSource)", r"EventSource"),
    ("send data out (sendBeacon)", r"navigator\s*\.\s*sendBeacon"),
    ("load code while running (import)", r"\bimport\s*\("),
    ("run text as code (eval)", r"\beval\s*\("),
    ("run text as code (Function)", r"\bnew\s+Function\b"),
    ("open a window", r"\bwindow\s*\.\s*open\b"),
    (
        "send the page somewhere else",
        r"\blocation\s*(?:\.\s*href\s*)?=[^=]",
    ),
    (
        "send the page somewhere else",
        r"\blocation\s*\.\s*(?:assign|replace)\s*\(",
    ),
    (
        "load a web address",
        r#"\b(?:src|href)\s*=\s*["']?\s*(?:https?|data|file):"#,
    ),
    (
        "load a web address",
        r#"url\(\s*["']?\s*(?:https?|data|file):"#,
    ),
    (
        "load a web address",
        r#"@import\s+(?:url\(\s*)?["']?\s*(?:https?|data|file):"#,
    ),
    ("run a script link", r"javascript\s*:"),
];

fn rules() -> &'static [(&'static str, Regex)] {
    static R: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    R.get_or_init(|| {
        RULES
            .iter()
            .map(|(what, pat)| {
                (
                    *what,
                    Regex::new(&format!("(?is){pat}")).expect("fixed pattern"),
                )
            })
            .collect()
    })
}

pub fn scan(files: &Files) -> Result<(), ScanError> {
    if files.index_html.len() + files.app_css.len() + files.app_js.len() > MAX_TOTAL_BYTES {
        return Err(ScanError::TooBig);
    }
    for text in [&files.index_html, &files.app_css, &files.app_js] {
        for (what, re) in rules() {
            if re.is_match(text) {
                return Err(ScanError::Refused(what));
            }
        }
    }
    Ok(())
}
