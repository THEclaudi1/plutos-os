//! The command bar's All mode (design 9.2.8): what a query finds and how it
//! is ranked, the groups shown (Calculator, Apps, Files, Settings,
//! Commands; at most [`MAX_PER_GROUP`] each), how often each app was
//! opened from Pikko, and the tokens that open results.
//!
//! Ranking: a prefix match beats a match at the start of a word, which
//! beats the letters appearing in order (a subsequence); among equals the
//! more used comes first, then the name. Launch counts live in
//! `$XDG_STATE_HOME/pikko/launch-counts.json` ([`COUNTS_FILE`]).
//!
//! Results are opened only by tokens the host issued with its latest
//! results for that surface ([`ResultTokens`], as Wi-Fi's tokens): a token
//! from older results, another surface or nowhere opens nothing, and "Open
//! with" names only an app the host listed for that result. Nothing here
//! takes a path, a command or free text from a page.
//!
//! What is typed, and every result, stays in the shell: none of it goes to
//! agentd or the network (only AI chat mode talks to agentd).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use pikko_bridge::{OpenWithApp, ResultAction, ResultGroup, ResultItem, ResultKind, Surface};

use crate::menubar::plain_text;

/// The most results in one group.
pub const MAX_PER_GROUP: usize = 8;
/// Where launch counts live, under `$XDG_STATE_HOME` (`~/.local/state`).
pub const COUNTS_FILE: &str = "pikko/launch-counts.json";
/// The most apps the counts file remembers.
pub const MAX_COUNTED: usize = 500;
/// The longest query looked at, in bytes.
pub const MAX_QUERY: usize = 200;
/// The shortest query that searches files by name (recent files match
/// from the first letter).
pub const MIN_NAME_SEARCH: usize = 2;
/// The longest result title and detail shown, in characters.
pub const MAX_TITLE: usize = 80;
pub const MAX_DETAIL: usize = 120;

/// A token that isn't in the latest results.
pub const STALE_RESULTS: &str = "Those results are out of date. Search again.";
/// An action the result doesn't offer.
pub const NOT_OFFERED: &str = "That can't be done with this result.";

/// Something a query may find: an app (by desktop id), a setting or a
/// command (by their own ids). `keywords` match by prefix or word start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: String,
    pub name: String,
    pub keywords: Vec<String>,
}

/// How well a query matches a name; the greater, the better.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MatchKind {
    /// The query's letters appear in order.
    Subsequence,
    /// A word of the name starts with the query.
    WordStart,
    /// The name starts with the query.
    Prefix,
}

/// A candidate that matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scored {
    pub id: String,
    pub name: String,
    pub kind: MatchKind,
}

/// Letters and digits only, lower case: "Wi-Fi" → "wifi".
fn compact(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// How `query` matches `name`, ignoring case (and, for a prefix, the
/// punctuation in either).
pub fn match_kind(query: &str, name: &str) -> Option<MatchKind> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some(MatchKind::Prefix);
    }
    let n = name.to_lowercase();
    let cq = compact(&q);
    if n.starts_with(&q) || (!cq.is_empty() && compact(&n).starts_with(&cq)) {
        return Some(MatchKind::Prefix);
    }
    let word_start = n
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .any(|w| w.starts_with(&q) || (!cq.is_empty() && w.starts_with(&cq)));
    if word_start {
        return Some(MatchKind::WordStart);
    }
    let mut letters = n.chars();
    let in_order = q
        .chars()
        .filter(|c| !c.is_whitespace())
        .all(|qc| letters.any(|nc| nc == qc));
    in_order.then_some(MatchKind::Subsequence)
}

/// The best way `query` matches `c`: its name, or (at most as a word
/// start) one of its keywords.
fn best_match(query: &str, c: &Candidate) -> Option<MatchKind> {
    let by_name = match_kind(query, &c.name);
    let by_keyword = c
        .keywords
        .iter()
        .filter_map(|k| match match_kind(query, k)? {
            MatchKind::Subsequence => None,
            _ => Some(MatchKind::WordStart),
        })
        .max();
    by_name.max(by_keyword)
}

/// The candidates `query` matches, best first: by [`MatchKind`], then the
/// most used (`uses`, by id), then by name. An empty query matches all.
pub fn rank(query: &str, items: &[Candidate], uses: &HashMap<String, u32>) -> Vec<Scored> {
    let mut out: Vec<(Scored, u32)> = items
        .iter()
        .filter_map(|c| {
            let kind = best_match(query, c)?;
            let n = uses.get(&c.id).copied().unwrap_or(0);
            Some((
                Scored {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    kind,
                },
                n,
            ))
        })
        .collect();
    out.sort_by(|(a, ua), (b, ub)| {
        b.kind
            .cmp(&a.kind)
            .then(ub.cmp(ua))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    out.into_iter().map(|(s, _)| s).collect()
}

/// The launch counts in `path` (`{"<desktop id>": n}`); none when the file
/// is missing or damaged.
pub fn load_uses(path: &Path) -> HashMap<String, u32> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    serde_json::from_str::<HashMap<String, u32>>(&text).unwrap_or_default()
}

/// Counts one more launch of `id` in `path` (the folder is made if
/// needed, for the user alone). The file is replaced whole through
/// [`write_private`](crate::clip::write_private), like the shell's other
/// files: a crash never leaves half of it, and nothing planted next to it
/// is written through. It keeps the [`MAX_COUNTED`] most used apps.
pub fn record_use(path: &Path, id: &str) -> std::io::Result<()> {
    let mut uses = load_uses(path);
    let n = uses.entry(id.to_owned()).or_insert(0);
    *n = n.saturating_add(1);
    if uses.len() > MAX_COUNTED {
        let mut v: Vec<(String, u32)> = uses.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v.truncate(MAX_COUNTED);
        uses = v.into_iter().collect();
    }
    crate::clip::write_private(path, serde_json::to_string(&uses)?.as_bytes(), false)
}

// ------------------------------------------------- settings, commands

/// The control centre's settings the command bar finds. Opening one opens
/// the control centre (on the command bar's screen).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Setting {
    WiFi,
    Bluetooth,
    Sound,
    Brightness,
    NightLight,
    Focus,
    /// "Where the AI may run".
    AiPlace,
}

impl Setting {
    pub const ALL: [Setting; 7] = [
        Setting::WiFi,
        Setting::Bluetooth,
        Setting::Sound,
        Setting::Brightness,
        Setting::NightLight,
        Setting::Focus,
        Setting::AiPlace,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Setting::WiFi => "Wi-Fi",
            Setting::Bluetooth => "Bluetooth",
            Setting::Sound => "Sound",
            Setting::Brightness => "Brightness",
            Setting::NightLight => "Night light",
            Setting::Focus => "Focus",
            Setting::AiPlace => "Where the AI may run",
        }
    }

    pub fn keywords(self) -> &'static [&'static str] {
        match self {
            Setting::WiFi => &["wireless", "network", "internet"],
            Setting::Bluetooth => &["headphones", "wireless"],
            Setting::Sound => &["volume", "speakers", "audio", "output"],
            Setting::Brightness => &["display", "screen"],
            Setting::NightLight => &["warm", "display", "screen"],
            Setting::Focus => &["do not disturb", "notifications", "quiet"],
            Setting::AiPlace => &["assistant", "cloud", "device", "privacy"],
        }
    }

    fn id(self) -> String {
        format!("setting:{self:?}")
    }
}

/// System commands. Log out, Restart and Shut down (which ask first) go
/// through the same flow as the menu bar's: "Shut down now?" with Cancel
/// focused, then apps asked to close, then the apps still open listed.
/// Empty Bin opens the Bin window, which asks first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Command {
    Lock,
    Sleep,
    LogOut,
    Restart,
    ShutDown,
    EmptyBin,
    /// Opens the Apps grid (every app, in sections).
    Apps,
}

impl Command {
    pub const ALL: [Command; 7] = [
        Command::Lock,
        Command::Sleep,
        Command::LogOut,
        Command::Restart,
        Command::ShutDown,
        Command::EmptyBin,
        Command::Apps,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Command::Lock => "Lock",
            Command::Sleep => "Sleep",
            Command::LogOut => "Log out",
            Command::Restart => "Restart",
            Command::ShutDown => "Shut down",
            Command::EmptyBin => "Empty Bin",
            Command::Apps => "Apps",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Command::Lock => "Lock the screen",
            Command::Sleep => "Put the computer to sleep",
            Command::LogOut => "End this session (asks first)",
            Command::Restart => "Restart the computer (asks first)",
            Command::ShutDown => "Turn the computer off (asks first)",
            Command::EmptyBin => "Delete what is in the Bin forever (asks first)",
            Command::Apps => "See every app, and pin one to the dock",
        }
    }

    pub fn keywords(self) -> &'static [&'static str] {
        match self {
            Command::Lock => &["lock screen", "away"],
            Command::Sleep => &["suspend"],
            Command::LogOut => &["sign out", "logout", "log off", "end session"],
            Command::Restart => &["reboot", "restart computer"],
            Command::ShutDown => &["power off", "shutdown", "turn off", "switch off"],
            Command::EmptyBin => &["trash", "empty trash", "delete forever"],
            Command::Apps => &["all apps", "applications", "app grid", "launchpad"],
        }
    }

    fn id(self) -> String {
        format!("command:{self:?}")
    }
}

// ----------------------------------------------------------- groups

/// What a result opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// An installed app, by desktop id.
    App(String),
    /// A file or folder (from the recent list or the name search).
    File(PathBuf),
    Setting(Setting),
    Command(Command),
    /// The calculator's answer (opening it copies it).
    Answer(String),
    /// "Present on {monitor}" (the screen's connector name), or "Stop
    /// presenting" (`None`).
    Present(Option<String>),
}

/// A result before it has a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub title: String,
    pub detail: String,
    pub target: Target,
    /// The apps it may be opened with (files only; the host fills it).
    pub open_with: Vec<OpenWithApp>,
    /// It may be pinned to the dock (an app not pinned yet).
    pub pinnable: bool,
}

/// What the host found for a query in All mode. `files` are already
/// ranked ([`rank_files`]); `answer` is the calculator's, if any.
pub struct Sources<'a> {
    pub query: &'a str,
    pub apps: &'a [Candidate],
    pub uses: &'a HashMap<String, u32>,
    /// The dock's pinned apps, by desktop id.
    pub pinned: &'a [String],
    pub files: &'a [PathBuf],
    pub home: &'a Path,
    pub answer: Option<String>,
}

/// The All mode's groups for `s`, in the order shown: the calculator's
/// answer, apps, files, settings, commands (empty ones left out, each cut
/// to [`MAX_PER_GROUP`]). Settings and commands show only once something
/// is typed.
pub fn all_groups(s: &Sources<'_>) -> Vec<(ResultKind, Vec<Listed>)> {
    let query = s.query.trim();
    let mut groups = Vec::new();
    if let Some(answer) = &s.answer {
        groups.push((
            ResultKind::Calculator,
            vec![Listed {
                title: plain_text(answer, MAX_TITLE),
                detail: plain_text(query, MAX_DETAIL),
                target: Target::Answer(answer.clone()),
                open_with: Vec::new(),
                pinnable: false,
            }],
        ));
    }
    let apps: Vec<Listed> = rank(query, s.apps, s.uses)
        .into_iter()
        .take(MAX_PER_GROUP)
        .map(|a| Listed {
            title: plain_text(&a.name, MAX_TITLE),
            detail: "Application".to_owned(),
            pinnable: !s.pinned.contains(&a.id),
            target: Target::App(a.id),
            open_with: Vec::new(),
        })
        .collect();
    groups.push((ResultKind::Apps, apps));
    let files: Vec<Listed> = s
        .files
        .iter()
        .take(MAX_PER_GROUP)
        .map(|p| {
            let (title, detail) = file_view(p, s.home);
            Listed {
                title,
                detail,
                target: Target::File(p.clone()),
                open_with: Vec::new(),
                pinnable: false,
            }
        })
        .collect();
    groups.push((ResultKind::Files, files));
    if !query.is_empty() {
        let settings: Vec<Candidate> = Setting::ALL
            .iter()
            .map(|st| Candidate {
                id: st.id(),
                name: st.name().to_owned(),
                keywords: st.keywords().iter().map(|k| (*k).to_owned()).collect(),
            })
            .collect();
        let found: Vec<Listed> = rank(query, &settings, &HashMap::new())
            .into_iter()
            .filter_map(|r| Setting::ALL.into_iter().find(|st| st.id() == r.id))
            .take(MAX_PER_GROUP)
            .map(|st| Listed {
                title: st.name().to_owned(),
                detail: "Control centre".to_owned(),
                target: Target::Setting(st),
                open_with: Vec::new(),
                pinnable: false,
            })
            .collect();
        groups.push((ResultKind::Settings, found));
        let commands: Vec<Candidate> = Command::ALL
            .iter()
            .map(|c| Candidate {
                id: c.id(),
                name: c.name().to_owned(),
                keywords: c.keywords().iter().map(|k| (*k).to_owned()).collect(),
            })
            .collect();
        let found: Vec<Listed> = rank(query, &commands, &HashMap::new())
            .into_iter()
            .filter_map(|r| Command::ALL.into_iter().find(|c| c.id() == r.id))
            .take(MAX_PER_GROUP)
            .map(|c| Listed {
                title: c.name().to_owned(),
                detail: c.detail().to_owned(),
                target: Target::Command(c),
                open_with: Vec::new(),
                pinnable: false,
            })
            .collect();
        groups.push((ResultKind::Commands, found));
    }
    groups.retain(|(_, items)| !items.is_empty());
    groups
}

/// What people call presenting, for "Present on {monitor}".
const PRESENT_KEYWORDS: [&str; 3] = ["presentation", "slides", "second screen"];

/// The Commands group's "Present on {monitor}" for each of `screens`
/// (connector, label: every screen but the main display, two or more
/// screens connected), or "Stop presenting" while `presenting`; those that
/// match `query` (nothing before something is typed).
pub fn present_commands(
    query: &str,
    screens: &[(String, String)],
    presenting: bool,
) -> Vec<Listed> {
    let query = query.trim();
    if query.is_empty() || screens.is_empty() {
        return Vec::new();
    }
    let keywords: Vec<String> = PRESENT_KEYWORDS.iter().map(|k| (*k).to_owned()).collect();
    let offered: Vec<(Candidate, Listed)> = if presenting {
        vec![(
            Candidate {
                id: "present:stop".to_owned(),
                name: "Stop presenting".to_owned(),
                keywords,
            },
            Listed {
                title: "Stop presenting".to_owned(),
                detail: "Show notifications again".to_owned(),
                target: Target::Present(None),
                open_with: Vec::new(),
                pinnable: false,
            },
        )]
    } else {
        screens
            .iter()
            .enumerate()
            .map(|(i, (head, label))| {
                let title = format!("Present on {}", plain_text(label, MAX_TITLE));
                (
                    Candidate {
                        id: format!("present:{i}"),
                        name: title.clone(),
                        keywords: keywords.clone(),
                    },
                    Listed {
                        title,
                        detail: "Extend to that screen and hold notifications".to_owned(),
                        target: Target::Present(Some(head.clone())),
                        open_with: Vec::new(),
                        pinnable: false,
                    },
                )
            })
            .collect()
    };
    let candidates: Vec<Candidate> = offered.iter().map(|(c, _)| c.clone()).collect();
    rank(query, &candidates, &HashMap::new())
        .into_iter()
        .filter_map(|r| offered.iter().find(|(c, _)| c.id == r.id))
        .take(MAX_PER_GROUP)
        .map(|(_, l)| l.clone())
        .collect()
}

/// The files to show for `query`: recent files whose name matches (as
/// they come, the most recent first), then the name search's finds by how
/// well they match; each once, at most [`MAX_PER_GROUP`]. No query: the
/// recent files.
pub fn rank_files(query: &str, recent: &[PathBuf], found: &[PathBuf]) -> Vec<PathBuf> {
    let query = query.trim();
    let name = |p: &PathBuf| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let mut out: Vec<PathBuf> = Vec::new();
    if query.is_empty() {
        out.extend(recent.iter().take(MAX_PER_GROUP).cloned());
        return out;
    }
    // Recent ones: a real match (not a mere subsequence), most recent first.
    for p in recent {
        if matches!(
            match_kind(query, &name(p)),
            Some(MatchKind::Prefix | MatchKind::WordStart)
        ) && !out.contains(p)
        {
            out.push(p.clone());
        }
    }
    let mut more: Vec<(MatchKind, &PathBuf)> = found
        .iter()
        .filter(|p| !out.contains(p))
        .map(|p| {
            (
                match_kind(query, &name(p)).unwrap_or(MatchKind::Subsequence),
                p,
            )
        })
        .collect();
    // Stable: equals keep the search's order (nearest first).
    more.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, p) in more {
        if !out.contains(p) {
            out.push(p.clone());
        }
    }
    out.truncate(MAX_PER_GROUP);
    out
}

/// A file as the command bar shows it: its name, and its folder with the
/// home folder written `~`, both plain text.
pub fn file_view(path: &Path, home: &Path) -> (String, String) {
    let title = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    let folder = path.parent().unwrap_or(Path::new("/"));
    let detail = match folder.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.to_string_lossy()),
        Err(_) => folder.to_string_lossy().into_owned(),
    };
    (
        plain_text(&title, MAX_TITLE),
        plain_text(&detail, MAX_DETAIL),
    )
}

// ----------------------------------------------------------- tokens

/// What an action on a result does, once the host has checked it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    Open(Target),
    /// Opens the file with the app (one the host listed for it).
    OpenWith(PathBuf, String),
    CopyPath(PathBuf),
    /// Pins the app (by desktop id) to the dock.
    Pin(String),
}

#[derive(Debug, Clone)]
struct Issued {
    target: Target,
    open_with: Vec<String>,
    pinnable: bool,
}

/// The tokens each surface was given with its latest results. A token is
/// valid only for the surface it was issued to, and only until that
/// surface gets new results.
#[derive(Debug, Default)]
pub struct ResultTokens {
    lists: HashMap<Surface, HashMap<String, Issued>>,
}

impl ResultTokens {
    /// Gives `groups` to `surface` with fresh tokens (unguessable, never
    /// reused), replacing the tokens of its earlier results. Empty groups
    /// are left out; each group is cut to [`MAX_PER_GROUP`].
    pub fn issue(
        &mut self,
        surface: Surface,
        groups: Vec<(ResultKind, Vec<Listed>)>,
    ) -> Vec<ResultGroup> {
        let mut map = HashMap::new();
        let out = groups
            .into_iter()
            .filter(|(_, items)| !items.is_empty())
            .map(|(kind, items)| ResultGroup {
                kind,
                items: items
                    .into_iter()
                    .take(MAX_PER_GROUP)
                    .map(|l| {
                        let token = uuid::Uuid::new_v4().simple().to_string();
                        let copyable = matches!(l.target, Target::File(_));
                        let pinnable = l.pinnable && matches!(l.target, Target::App(_));
                        map.insert(
                            token.clone(),
                            Issued {
                                target: l.target,
                                open_with: l
                                    .open_with
                                    .iter()
                                    .map(|a| a.desktop_id.clone())
                                    .collect(),
                                pinnable,
                            },
                        );
                        ResultItem {
                            token,
                            title: l.title,
                            detail: l.detail,
                            open_with: l.open_with,
                            copyable,
                            pinnable,
                        }
                    })
                    .collect(),
            })
            .collect();
        self.lists.insert(surface, map);
        out
    }

    /// What `token` opens, when it is in `surface`'s latest results.
    pub fn resolve(&self, surface: Surface, token: &str) -> Option<&Target> {
        self.lists.get(&surface)?.get(token).map(|i| &i.target)
    }

    /// `action` on the result `token` names, when that result offers it.
    pub fn act(
        &self,
        surface: Surface,
        token: &str,
        action: &ResultAction,
    ) -> Result<Act, &'static str> {
        let issued = self
            .lists
            .get(&surface)
            .and_then(|l| l.get(token))
            .ok_or(STALE_RESULTS)?;
        match (action, &issued.target) {
            (ResultAction::Open, t) => Ok(Act::Open(t.clone())),
            (ResultAction::OpenWith { desktop_id }, Target::File(p))
                if issued.open_with.contains(desktop_id) =>
            {
                Ok(Act::OpenWith(p.clone(), desktop_id.clone()))
            }
            (ResultAction::CopyPath, Target::File(p)) => Ok(Act::CopyPath(p.clone())),
            (ResultAction::PinToDock, Target::App(id)) if issued.pinnable => {
                Ok(Act::Pin(id.clone()))
            }
            _ => Err(NOT_OFFERED),
        }
    }

    /// Forgets `surface`'s results (its view was freed).
    pub fn clear(&mut self, surface: Surface) {
        self.lists.remove(&surface);
    }
}
