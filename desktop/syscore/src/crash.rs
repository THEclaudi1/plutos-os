//! Crash and OOM-kill events from the journal, and the scrubbed report link.
use crate::text::clean_label;
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const COREDUMP_MESSAGE_ID: &str = "fc2e22bc6ee647b6b90729ab34a250b1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crash {
    pub pid: u32,
    pub comm: String,
    pub exe: String,
    pub signal: String,
    pub user_unit: Option<String>,
    pub at_unix: u64,
    pub trace: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OomKill {
    pub unit: String,
    pub at_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemEvent {
    Crash(Crash),
    OomKill(OomKill),
}

fn plain(s: &str) -> bool {
    !s.chars().any(char::is_control)
}

/// A journal field as a string; non-string values (byte arrays) are refused.
fn field<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k)?.as_str()
}

fn micros_to_secs(v: &Value, k: &str) -> Option<u64> {
    field(v, k)?.parse::<u64>().ok().map(|m| m / 1_000_000)
}

pub fn parse_journal_line(line: &str) -> Option<SystemEvent> {
    let v: Value = serde_json::from_str(line).ok()?;
    if !v.is_object() {
        return None;
    }
    if field(&v, "MESSAGE_ID") == Some(COREDUMP_MESSAGE_ID) {
        let pid = field(&v, "COREDUMP_PID")?.parse::<u32>().ok()?;
        let comm = field(&v, "COREDUMP_COMM")?;
        let exe = field(&v, "COREDUMP_EXE").unwrap_or("");
        let signal = field(&v, "COREDUMP_SIGNAL_NAME")?;
        let unit = field(&v, "COREDUMP_USER_UNIT");
        if !plain(comm) || !plain(exe) || !plain(signal) || !unit.is_none_or(plain) {
            return None;
        }
        let at_unix = micros_to_secs(&v, "COREDUMP_TIMESTAMP")
            .or_else(|| micros_to_secs(&v, "__REALTIME_TIMESTAMP"))?;
        return Some(SystemEvent::Crash(Crash {
            pid,
            comm: comm.to_owned(),
            exe: exe.to_owned(),
            signal: signal.to_owned(),
            user_unit: unit.filter(|u| !u.is_empty()).map(str::to_owned),
            at_unix,
            trace: field(&v, "MESSAGE").unwrap_or("").to_owned(),
        }));
    }
    if field(&v, "SYSLOG_IDENTIFIER") == Some("systemd-oomd") {
        let msg = field(&v, "MESSAGE")?;
        let rest = msg.strip_prefix("Killed ")?;
        let cgroup = rest.split_whitespace().next()?;
        let unit = cgroup.rsplit('/').next()?;
        if unit.is_empty() || !plain(unit) {
            return None;
        }
        return Some(SystemEvent::OomKill(OomKill {
            unit: unit.to_owned(),
            at_unix: micros_to_secs(&v, "__REALTIME_TIMESTAMP")?,
        }));
    }
    None
}

pub fn is_reportable(c: &Crash) -> bool {
    if !matches!(
        c.signal.as_str(),
        "SIGSEGV" | "SIGABRT" | "SIGBUS" | "SIGILL" | "SIGFPE"
    ) {
        return false;
    }
    let exe_base = c.exe.rsplit('/').next().unwrap_or("");
    for n in [c.comm.as_str(), exe_base] {
        if matches!(
            n,
            "pikko-shell" | "pikko-safe" | "agentd" | "labwc" | "pikko-labwc"
        ) || n.starts_with("WebKit")
        {
            return false;
        }
    }
    true
}

/// `app-pikko-<id>-<rand>.scope` gives `<id>`.
pub fn app_from_unit(unit: &str) -> Option<String> {
    let rest = unit.strip_prefix("app-pikko-")?.strip_suffix(".scope")?;
    let (id, rand) = rest.rsplit_once('-')?;
    if id.is_empty() || rand.is_empty() {
        return None;
    }
    Some(id.to_owned())
}

/// Name for the notice, and the desktop id when Reopen is allowed.
pub fn display_name(
    c: &Crash,
    desktop_name: impl Fn(&str) -> Option<String>,
) -> Option<(String, Option<String>)> {
    if let Some(id) = c.user_unit.as_deref().and_then(app_from_unit)
        && let Some(name) = desktop_name(&id)
    {
        let name = clean_label(&name, 64);
        if !name.is_empty() {
            return Some((name, Some(id)));
        }
    }
    let comm = c.comm.as_str();
    if !comm.is_empty() && comm.chars().count() <= 32 && clean_label(comm, 32) == comm {
        return Some((comm.to_owned(), None));
    }
    None
}

#[derive(Debug, Clone, Default)]
pub struct ScrubCtx {
    pub home: String,
    pub user: String,
    pub host: String,
}

fn is_boundary(c: char) -> bool {
    c.is_whitespace() || matches!(c, '(' | '[' | '"' | '\'' | '=' | '<' | ',' | ':' | '{')
}

fn is_token_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, ')' | ']' | '"' | '\'' | '>' | ',' | '}')
}

fn allowed_path(p: &str) -> bool {
    ["/usr", "/lib", "/opt"]
        .iter()
        .any(|a| p == *a || p.strip_prefix(a).is_some_and(|r| r.starts_with('/')))
}

pub fn scrub(text: &str, home: &str, user: &str, host: &str) -> String {
    let mut t = text.to_owned();
    if !home.is_empty() && home != "/" {
        t = t.replace(home, "~");
    }
    let chars: Vec<char> = t.chars().collect();
    let mut out = String::with_capacity(t.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let at_start = i == 0 || is_boundary(chars[i - 1]);
        let starts_path = at_start && (c == '/' || (c == '~' && chars.get(i + 1) == Some(&'/')));
        if starts_path {
            let mut j = i;
            while j < chars.len() && !is_token_end(chars[j]) {
                j += 1;
            }
            let tok: String = chars[i..j].iter().collect();
            if c == '/' && allowed_path(&tok) {
                out.push_str(&tok);
            } else {
                out.push_str("<path>");
            }
            i = j;
        } else {
            out.push(c);
            i += 1;
        }
    }
    // Longer name first: a host like `kavin-laptop` contains the user `kavin`.
    let mut names = [user, host];
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    for name in names {
        if !name.is_empty() {
            out = out.replace(name, "");
        }
    }
    out
}

const REPORT_BASE: &str = "https://github.com/plutos-operating-system/plutos-os/issues/new";
const URL_MAX: usize = 6000;
const TRACE_LINES: usize = 12;

fn pct(s: &str) -> String {
    let mut o = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

pub fn report_url(
    c: &Crash,
    app_name: &str,
    pikko_version: &str,
    os_version: &str,
    ctx: &ScrubCtx,
) -> String {
    let clean = |s: &str, n: usize| scrub(&clean_label(s, n), &ctx.home, &ctx.user, &ctx.host);
    let app = clean(app_name, 64);
    let signal = clean(&c.signal, 16);
    let title = format!("{app} crashed ({signal})");
    let head = format!(
        "App: {app}\nPikko version: {}\nOS version: {}\nSignal: {signal}\n\nTrace:\n",
        clean(pikko_version, 32),
        clean(os_version, 64)
    );
    let scrubbed = scrub(&c.trace, &ctx.home, &ctx.user, &ctx.host);
    let trace: Vec<char> = scrubbed
        .lines()
        .take(TRACE_LINES)
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .collect();

    let build = |n: usize| {
        let body: String = format!("{head}{}", trace[..n].iter().collect::<String>());
        format!("{REPORT_BASE}?title={}&body={}", pct(&title), pct(&body))
    };
    let (mut lo, mut hi) = (0usize, trace.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if build(mid).len() <= URL_MAX {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    build(lo)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coalesced {
    First,
    Repeat { count: u32 },
}

/// Crashes of the same app within 60 s of the previous one fold into one notice.
#[derive(Debug, Default)]
pub struct Coalescer {
    seen: HashMap<String, (Instant, u32)>,
}

impl Coalescer {
    pub fn record(&mut self, app: &str, now: Instant) -> Coalesced {
        let window = Duration::from_secs(60);
        match self.seen.get_mut(app) {
            Some((last, count)) if now.saturating_duration_since(*last) <= window => {
                *last = now;
                *count += 1;
                Coalesced::Repeat { count: *count }
            }
            _ => {
                self.seen.insert(app.to_owned(), (now, 1));
                Coalesced::First
            }
        }
    }
}
