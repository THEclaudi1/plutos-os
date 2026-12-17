//! Classifies a typed command line as dangerous. The line is only tokenized, never executed.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DangerId {
    RmRecursive,
    DiskFormat,
    DdToDevice,
    ChmodRecursive,
    DeviceRedirect,
    ForkBomb,
    PipeToShell,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Safer {
    pub label: String,
    pub replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub id: DangerId,
    pub title: String,
    pub plain: String,
    pub safer: Option<Safer>,
}

fn warn(id: DangerId, title: &str, plain: &str) -> Warning {
    Warning {
        id,
        title: title.into(),
        plain: plain.into(),
        safer: None,
    }
}

struct Segment {
    words: Vec<String>,
    /// True when this segment receives the output of the previous one through `|`.
    piped_from_prev: bool,
}

/// Split on `; && || | &`, newlines, `$(`, `(`, `)` and backticks outside quotes; remove quotes.
fn tokenize(line: &str) -> Vec<Segment> {
    let mut segs = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut has_word = false;
    let mut piped = false;
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut single = false;
    let mut double = false;

    macro_rules! end_word {
        () => {
            if has_word {
                words.push(std::mem::take(&mut cur));
                has_word = false;
            }
        };
    }
    macro_rules! end_seg {
        ($pipe:expr) => {
            end_word!();
            if !words.is_empty() {
                segs.push(Segment {
                    words: std::mem::take(&mut words),
                    piped_from_prev: piped,
                });
            }
            piped = $pipe;
        };
    }

    while i < chars.len() {
        let c = chars[i];
        if single {
            if c == '\'' {
                single = false;
            } else {
                cur.push(c);
            }
        } else if double {
            match c {
                '"' => double = false,
                '\\' if i + 1 < chars.len() => {
                    i += 1;
                    cur.push(chars[i]);
                }
                _ => cur.push(c),
            }
        } else {
            match c {
                '\'' => {
                    single = true;
                    has_word = true;
                }
                '"' => {
                    double = true;
                    has_word = true;
                }
                '\\' if i + 1 < chars.len() => {
                    i += 1;
                    cur.push(chars[i]);
                    has_word = true;
                }
                c if c.is_whitespace() && c != '\n' => end_word!(),
                '\n' | ';' | '(' | ')' | '`' => {
                    end_seg!(false);
                }
                '$' if chars.get(i + 1) == Some(&'(') => {
                    i += 1;
                    end_seg!(false);
                }
                '|' => {
                    if chars.get(i + 1) == Some(&'|') {
                        i += 1;
                        end_seg!(false);
                    } else {
                        end_seg!(true);
                    }
                }
                '&' => {
                    if chars.get(i + 1) == Some(&'&') {
                        i += 1;
                    }
                    end_seg!(false);
                }
                _ => {
                    cur.push(c);
                    has_word = true;
                }
            }
        }
        i += 1;
    }
    if has_word {
        words.push(cur);
    }
    if !words.is_empty() {
        segs.push(Segment {
            words,
            piped_from_prev: piped,
        });
    }
    segs
}

fn basename(w: &str) -> &str {
    w.rsplit('/').next().unwrap_or(w)
}

fn is_assignment(w: &str) -> bool {
    match w.find('=') {
        Some(p) if p > 0 => w[..p]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_'),
        _ => false,
    }
}

/// Drop `sudo env command nohup time` prefixes (with their options and assignments).
fn strip_prefixes(words: &[String]) -> &[String] {
    let mut i = 0;
    while i < words.len() {
        let b = basename(&words[i]);
        if matches!(b, "sudo" | "env" | "command" | "nohup" | "time") {
            i += 1;
            while i < words.len()
                && (words[i].starts_with('-') || (b == "env" && is_assignment(&words[i])))
            {
                i += 1;
            }
        } else if is_assignment(&words[i]) {
            i += 1;
        } else {
            break;
        }
    }
    &words[i..]
}

/// Words that are options, and the plain targets (everything after `--` is a target).
fn split_args(args: &[String]) -> (Vec<&str>, Vec<&str>) {
    let (mut flags, mut targets) = (Vec::new(), Vec::new());
    let mut only_targets = false;
    for a in args {
        if only_targets {
            targets.push(a.as_str());
        } else if a == "--" {
            only_targets = true;
        } else if a.starts_with('-') && a.len() > 1 {
            flags.push(a.as_str());
        } else {
            targets.push(a.as_str());
        }
    }
    (flags, targets)
}

fn has_flag(flags: &[&str], short: &[char], long: &str) -> bool {
    flags.iter().any(|f| {
        if let Some(l) = f.strip_prefix("--") {
            l == long
        } else {
            f[1..].chars().any(|c| short.contains(&c))
        }
    })
}

fn norm(t: &str) -> &str {
    let n = t.trim_end_matches('/');
    if n.is_empty() && t.starts_with('/') {
        "/"
    } else {
        n
    }
}

fn is_root_like(t: &str) -> bool {
    matches!(norm(t), "/" | "~" | "$HOME" | "${HOME}" | "*") || t == "/*" || t == "~/*"
}

fn is_system_dir(t: &str) -> bool {
    let n = norm(t);
    let base = n.strip_suffix("/*").unwrap_or(n);
    matches!(base, "/etc" | "/usr" | "/bin" | "/boot" | "/lib" | "/var")
}

fn has_wildcard(t: &str) -> bool {
    t.contains(['*', '?', '['])
}

fn shell_quote(t: &str) -> String {
    let plain = !t.is_empty()
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./~-".contains(c));
    if plain {
        t.to_string()
    } else {
        format!("'{}'", t.replace('\'', "'\\''"))
    }
}

fn is_device_path(p: &str) -> bool {
    p.starts_with("/dev/sd") || p.starts_with("/dev/nvme")
}

fn classify_segment(seg: &Segment, prev_was_fetch: bool) -> Option<Warning> {
    let words = strip_prefixes(&seg.words);
    let cmd = basename(words.first()?);
    let args = &words[1..];

    // A redirect to a raw disk, in any command.
    let mut k = 0;
    while k < seg.words.len() {
        let w = &seg.words[k];
        let t = w.trim_start_matches(|c: char| c.is_ascii_digit());
        if t.starts_with('>') {
            let rest = t.trim_start_matches('>');
            let target = if rest.is_empty() {
                seg.words.get(k + 1).map(String::as_str).unwrap_or("")
            } else {
                rest
            };
            if is_device_path(target) {
                return Some(warn(
                    DangerId::DeviceRedirect,
                    "Writes straight onto a disk",
                    "This writes over a whole disk, wiping what is on it.",
                ));
            }
        }
        k += 1;
    }

    if prev_was_fetch && seg.piped_from_prev && matches!(cmd, "sh" | "bash" | "zsh" | "dash") {
        return Some(warn(
            DangerId::PipeToShell,
            "Runs a download without looking",
            "This downloads a script and runs it straight away, before you can read what it does.",
        ));
    }

    match cmd {
        "rm" => {
            let (flags, targets) = split_args(args);
            let recursive = has_flag(&flags, &['r', 'R'], "recursive");
            let force = has_flag(&flags, &['f'], "force");
            if recursive && (force || targets.iter().any(|t| is_root_like(t))) {
                let mut w = warn(
                    DangerId::RmRecursive,
                    "Deletes files for good",
                    "`rm -rf` deletes files for good. They don't go to the Bin.",
                );
                let safe = !targets.is_empty()
                    && targets
                        .iter()
                        .all(|t| !has_wildcard(t) && !is_root_like(t) && norm(t) != "/");
                if safe {
                    let list: Vec<String> = targets.iter().map(|t| shell_quote(t)).collect();
                    w.safer = Some(Safer {
                        label: "Move to Bin instead".into(),
                        replacement: format!("gio trash -- {}", list.join(" ")),
                    });
                }
                return Some(w);
            }
            None
        }
        c if c.starts_with("mkfs") || c == "wipefs" => Some(warn(
            DangerId::DiskFormat,
            "Erases a disk",
            "This formats or wipes a disk. Everything on it is lost.",
        )),
        "dd" => {
            if args
                .iter()
                .any(|a| a.strip_prefix("of=").is_some_and(is_device_path))
            {
                Some(warn(
                    DangerId::DdToDevice,
                    "Writes straight onto a disk",
                    "`dd` writing to a disk replaces everything on it.",
                ))
            } else {
                None
            }
        }
        "chmod" | "chown" => {
            let (flags, targets) = split_args(args);
            if has_flag(&flags, &['R'], "recursive")
                && targets.iter().any(|t| is_root_like(t) || is_system_dir(t))
            {
                Some(warn(
                    DangerId::ChmodRecursive,
                    "Changes permissions across the system",
                    "This changes who can use every file in a system folder. It can stop your computer starting.",
                ))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn is_fork_bomb(line: &str) -> bool {
    let squashed: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    squashed.contains(":(){:|:&};:")
}

/// Returns a warning when any part of `line` is dangerous. Never executes anything.
pub fn classify(line: &str) -> Option<Warning> {
    if is_fork_bomb(line) {
        return Some(warn(
            DangerId::ForkBomb,
            "Freezes the computer",
            "This is a fork bomb. It starts copies of itself until the computer stops responding.",
        ));
    }
    let segs = tokenize(line);
    let mut prev_fetch = false;
    for seg in &segs {
        if !seg.piped_from_prev {
            prev_fetch = false;
        }
        if let Some(w) = classify_segment(seg, prev_fetch) {
            return Some(w);
        }
        let words = strip_prefixes(&seg.words);
        prev_fetch = words
            .first()
            .is_some_and(|c| matches!(basename(c), "curl" | "wget"));
    }
    None
}
