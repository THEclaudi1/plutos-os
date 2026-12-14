//! `# question` lines typed at the prompt, and checks on a suggested command.

const MAX_ASK_CHARS: usize = 500;
const MAX_SUGGESTION_CHARS: usize = 1000;

/// A line whose first non-blank character is `#` is a question for the assistant.
pub fn parse_ask(line: &str) -> Option<String> {
    let t = line.trim_start();
    if !t.starts_with('#') {
        return None;
    }
    let q = t
        .trim_start_matches(|c: char| c == '#' || c.is_whitespace())
        .trim_end();
    if q.is_empty() || q.chars().count() > MAX_ASK_CHARS {
        return None;
    }
    Some(q.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestionRefusal {
    Empty,
    MultiLine,
    TooLong,
    ControlChars,
}

impl SuggestionRefusal {
    pub fn words(&self) -> &'static str {
        match self {
            Self::MultiLine => {
                "That suggestion has more than one line, so I haven't put it at your prompt. Here it is to read."
            }
            Self::TooLong => {
                "That suggestion is too long, so I haven't put it at your prompt. Here it is to read."
            }
            Self::ControlChars => {
                "That suggestion has hidden control characters, so I haven't put it at your prompt. Here it is to read."
            }
            Self::Empty => {
                "There was no command in that suggestion, so there is nothing to put at your prompt."
            }
        }
    }
}

fn is_control(c: char) -> bool {
    let n = c as u32;
    n < 0x20 || n == 0x7f || (0x80..=0x9f).contains(&n)
}

/// A suggestion may reach the prompt only as one plain line.
pub fn validate_suggestion(cmd: &str) -> Result<String, SuggestionRefusal> {
    if cmd.contains(['\n', '\r']) {
        return Err(SuggestionRefusal::MultiLine);
    }
    if cmd.chars().any(is_control) {
        return Err(SuggestionRefusal::ControlChars);
    }
    if cmd.chars().count() > MAX_SUGGESTION_CHARS {
        return Err(SuggestionRefusal::TooLong);
    }
    if cmd.trim().is_empty() {
        return Err(SuggestionRefusal::Empty);
    }
    Ok(cmd.to_string())
}
