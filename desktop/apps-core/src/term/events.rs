//! Shell integration events. Wire: `v1 <nonce> <kind> <fields...>`, text base64, at most 4 KB.

pub const MAX_LINE_BYTES: usize = 4096;
pub const MAX_TYPED_LINE_BYTES: usize = 2900;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellEvent {
    Prompt,
    Command {
        text_len: u32,
    },
    Done {
        exit: i32,
        millis: u64,
    },
    Cwd {
        path: String,
    },
    /// The git branch of the working folder, read by the shell from `.git/HEAD` (no `git` run).
    /// `None` outside a repository.
    Git {
        branch: Option<String>,
    },
    Line {
        text: String,
        truncated: bool,
    },
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Strict standard base64 with padding. Anything else is `None`.
pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if !b.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(b.len() / 4 * 3);
    let groups = b.len() / 4;
    for (gi, g) in b.chunks(4).enumerate() {
        let last = gi + 1 == groups;
        let pad = g.iter().rev().take_while(|&&c| c == b'=').count();
        if pad > 2 || (pad > 0 && !last) {
            return None;
        }
        let mut n: u32 = 0;
        for (i, &c) in g.iter().enumerate() {
            let v = if i >= 4 - pad {
                0
            } else {
                ALPHABET.iter().position(|&a| a == c)? as u32
            };
            n = n << 6 | v;
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Some(out)
}

fn decode_text(s: &str, max: usize) -> Option<String> {
    let bytes = b64_decode(s)?;
    if bytes.len() > max {
        return None;
    }
    String::from_utf8(bytes).ok()
}

pub const MAX_BRANCH_CHARS: usize = 100;

/// A branch is shown only when it is plain: letters, digits and `._/+@-`. The shell sends it
/// unencoded, so anything else is dropped here rather than drawn.
pub fn valid_branch(b: &str) -> bool {
    !b.is_empty()
        && b.chars().count() <= MAX_BRANCH_CHARS
        && b != "-"
        && b.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._/+@-".contains(c))
}

/// Parses one wire line. A wrong nonce, version or field gives `None`.
pub fn parse_line(line: &str, nonce: &str) -> Option<ShellEvent> {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.len() > MAX_LINE_BYTES || nonce.is_empty() {
        return None;
    }
    let parts: Vec<&str> = line.split(' ').collect();
    if parts.len() < 3 || parts[0] != "v1" || parts[1] != nonce {
        return None;
    }
    let f = &parts[3..];
    match (parts[2], f.len()) {
        ("prompt", 0) => Some(ShellEvent::Prompt),
        ("command", 1) => Some(ShellEvent::Command {
            text_len: f[0].parse().ok()?,
        }),
        ("done", 2) => Some(ShellEvent::Done {
            exit: f[0].parse().ok()?,
            millis: f[1].parse().ok()?,
        }),
        ("cwd", 1) => {
            let path = decode_text(f[0], MAX_LINE_BYTES)?;
            if path.contains('\0') {
                return None;
            }
            Some(ShellEvent::Cwd { path })
        }
        ("git", 1) => {
            if f[0] == "-" {
                return Some(ShellEvent::Git { branch: None });
            }
            valid_branch(f[0]).then(|| ShellEvent::Git {
                branch: Some(f[0].to_string()),
            })
        }
        ("line", 2) => {
            let truncated = match f[1] {
                "0" => false,
                "1" => true,
                _ => return None,
            };
            Some(ShellEvent::Line {
                text: decode_text(f[0], MAX_TYPED_LINE_BYTES)?,
                truncated,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: &str = "abc123";

    #[test]
    fn the_four_marks_parse() {
        // A: prompt, C: command starts (output begins), D: done with the exit code.
        assert_eq!(parse_line("v1 abc123 prompt", N), Some(ShellEvent::Prompt));
        assert_eq!(
            parse_line("v1 abc123 command 12", N),
            Some(ShellEvent::Command { text_len: 12 })
        );
        assert_eq!(
            parse_line("v1 abc123 done 130 4521\n", N),
            Some(ShellEvent::Done {
                exit: 130,
                millis: 4521
            })
        );
        assert_eq!(
            parse_line("v1 abc123 done -1 0", N),
            Some(ShellEvent::Done {
                exit: -1,
                millis: 0
            })
        );
    }

    #[test]
    fn a_wrong_nonce_version_or_field_is_dropped() {
        assert_eq!(parse_line("v1 other prompt", N), None);
        assert_eq!(parse_line("v2 abc123 prompt", N), None);
        assert_eq!(parse_line("v1 abc123 prompt extra", N), None);
        assert_eq!(parse_line("v1 abc123 done x 1", N), None);
        assert_eq!(parse_line("v1 abc123 done 1", N), None);
        assert_eq!(parse_line("v1  prompt", ""), None);
    }

    #[test]
    fn cwd_is_base64_and_never_has_a_nul() {
        let ok = format!("v1 abc123 cwd {}", b64_encode(b"/home/a b"));
        assert_eq!(
            parse_line(&ok, N),
            Some(ShellEvent::Cwd {
                path: "/home/a b".into()
            })
        );
        let nul = format!("v1 abc123 cwd {}", b64_encode(b"/a\0b"));
        assert_eq!(parse_line(&nul, N), None);
    }

    #[test]
    fn git_branch_is_plain_or_dash() {
        assert_eq!(
            parse_line("v1 abc123 git main", N),
            Some(ShellEvent::Git {
                branch: Some("main".into())
            })
        );
        assert_eq!(
            parse_line("v1 abc123 git feature/x-1.2_y@z+w", N),
            Some(ShellEvent::Git {
                branch: Some("feature/x-1.2_y@z+w".into())
            })
        );
        assert_eq!(
            parse_line("v1 abc123 git -", N),
            Some(ShellEvent::Git { branch: None })
        );
        // Anything that could be drawn as something else is refused.
        assert_eq!(parse_line("v1 abc123 git a;b", N), None);
        assert_eq!(parse_line("v1 abc123 git a\u{1b}b", N), None);
        assert_eq!(parse_line("v1 abc123 git", N), None);
        let long = format!("v1 abc123 git {}", "a".repeat(MAX_BRANCH_CHARS + 1));
        assert_eq!(parse_line(&long, N), None);
    }
}
