//! Settings' Language & region page: the language of the person's own
//! account, the regional formats, the keyboard layouts and the input methods.
//!
//! Rules this module keeps:
//! - A language or region is set only from `locale -a` (fixed argv, parsed by
//!   `pikko_syscore::locales`). The language goes to AccountsService
//!   `SetLanguage` for the person's own account only; it takes effect at the
//!   next sign-in.
//! - A layout is accepted only if xkeyboard-config's `evdev.xml` lists it. At
//!   least one stays set, so a person is never left without a keyboard.
//!   System-kept (`ibus`) sources already in the list are kept, never dropped.
//! - Input methods are accepted only from the installed list (fcitx5's
//!   Chinese Pinyin, Japanese Mozc and Korean Hangul engines, and the m17n
//!   tables for the Indic languages and Arabic, and only when fcitx5 is
//!   installed). The profile
//!   is written to `~/.config/fcitx5/profile`; the first time it replaces a
//!   file, the old one is kept beside it as `profile.before-pikko`. The
//!   `Fcitx5` pref is what starts and stops the unit (the shell follows it).
//! - Nothing is installed from here.

use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use pikko_app_bridge::{
    ImChoice, LangChoice, LangFormats, LangInfoReply, LangSource, LangSourceKind, LayoutChoice,
};
use pikko_syscore::fcitx::{parse_profile, profile};
use pikko_syscore::formats::samples_now;
use pikko_syscore::locales::{Locale, parse_locale_a};
use pikko_syscore::prefs::{PrefKey, PrefValue};
use pikko_syscore::text::clean_label;
use pikko_syscore::xkb::{Source, layouts, sources_to_gvariant};
use serde_json::Value;
use zbus::{Connection, Proxy};

use super::access::compose_and_reload;
use super::prefs::Prefs;

const FAILED: &str = "I couldn't change that.";
const NOT_A_LANGUAGE: &str = "That language isn't installed on this computer.";
const NOT_A_LAYOUT: &str = "That keyboard layout isn't one I can offer.";
const NO_LAYOUTS: &str = "I can't list keyboard layouts on this computer.";
const NEED_ONE: &str = "Keep at least one keyboard layout.";
const NOT_AN_IM: &str = "That way of typing isn't installed on this computer.";
const NO_FCITX: &str =
    "Typing in another language needs the input-method add-on. Ask Plutos to add it.";
const NOT_APPLIED: &str =
    "Saved, but the desktop hasn't picked it up yet. It will after you sign in again.";
const NO_ACCOUNTS: &str = "I can't reach your account to change the language.";

const LOCALE_BIN: &str = "/usr/bin/locale";
const GSETTINGS: &str = "/usr/bin/gsettings";
const INPUT_SCHEMA: &str = "org.gnome.desktop.input-sources";
const EVDEV_XML: &str = "/usr/share/X11/xkb/rules/evdev.xml";
const FCITX_BIN: &str = "/usr/bin/fcitx5";
const M17N_DIR: &str = "/usr/share/m17n";
const FCITX_IM_DIR: &str = "/usr/share/fcitx5/inputmethod";
const PACKAGE_DIR: &str = pikko_session::env::LABWC_CONFIG_DIR;
/// The most of any one of these files that is read.
const MAX_FILE: u64 = 4 * 1024 * 1024;
const MAX_LAYOUTS: usize = 8;

const ACCOUNTS: &str = "org.freedesktop.Accounts";
const ACCOUNTS_PATH: &str = "/org/freedesktop/Accounts";
const ACCOUNTS_USER: &str = "org.freedesktop.Accounts.User";

/// Where the page's inputs come from. All fixed in production; the test
/// hooks may replace the `locale -a` output with a file.
pub struct Language {
    evdev_xml: PathBuf,
    fcitx_bin: PathBuf,
    m17n_dir: PathBuf,
    fcitx_im_dir: PathBuf,
    fcitx_profile: PathBuf,
    package_dir: PathBuf,
    user_dir: Option<PathBuf>,
    runtime_dir: Option<PathBuf>,
}

/// The `locale -a` text.
fn locale_a() -> String {
    #[cfg(feature = "test-hooks")]
    if let Some(f) = std::env::var_os("PIKKO_LOCALE_A_FILE").filter(|p| !p.is_empty()) {
        return read_capped(Path::new(&f)).unwrap_or_default();
    }
    Command::new(LOCALE_BIN)
        .arg("-a")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

fn read_capped(p: &Path) -> Option<String> {
    let mut s = String::new();
    std::fs::File::open(p)
        .ok()?
        .take(MAX_FILE)
        .read_to_string(&mut s)
        .ok()?;
    Some(s)
}

/// The text `gsettings get` prints for the input sources, as a list of
/// (kind, id) pairs: every quoted string in order, taken two at a time.
pub fn parse_sources(text: &str) -> Vec<Source> {
    let mut strings: Vec<String> = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\'' && c != '"' {
            continue;
        }
        let mut s = String::new();
        loop {
            match chars.next() {
                None => return Vec::new(),
                Some('\\') => match chars.next() {
                    Some(e) => s.push(e),
                    None => return Vec::new(),
                },
                Some(ch) if ch == c => break,
                Some(ch) => s.push(ch),
            }
        }
        strings.push(s);
    }
    strings
        .chunks_exact(2)
        .filter_map(|p| match p[0].as_str() {
            "xkb" => Some(Source::Xkb(p[1].clone())),
            "ibus" => Some(Source::Ibus(p[1].clone())),
            _ => None,
        })
        .collect()
}

fn gsettings(args: &[&str]) -> Option<String> {
    let out = Command::new(GSETTINGS)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn read_sources() -> Vec<Source> {
    gsettings(&["get", INPUT_SCHEMA, "sources"])
        .map(|t| parse_sources(&t))
        .unwrap_or_default()
}

fn region_country(code: &str) -> &str {
    code.split('.')
        .next()
        .and_then(|b| b.split('_').nth(1))
        .unwrap_or("")
}

/// The locale list entry matching `current` by language (`en_IN` matches the
/// listed `en_US`), else `current` itself.
fn language_entry(list: &[LangChoice], current: &str) -> String {
    let lang = |c: &str| c.split(['_', '.']).next().unwrap_or("").to_owned();
    if let Some(exact) = list.iter().find(|l| l.code == current) {
        return exact.code.clone();
    }
    let want = lang(current);
    list.iter()
        .find(|l| !want.is_empty() && lang(&l.code) == want)
        .map(|l| l.code.clone())
        .unwrap_or_else(|| current.to_owned())
}

/// The `fcitx5` profile's `Default Layout` for an xkb id (`in+tam` is `in-tam`).
fn fcitx_layout(id: &str) -> String {
    id.replace('+', "-")
}

fn ids_unique_ok(ids: &[String]) -> bool {
    ids.iter().enumerate().all(|(i, id)| !ids[..i].contains(id))
}

/// fcitx5's own engines that can be offered: the id fcitx5 knows them by,
/// and how each is shown (in its own language).
const FCITX_ENGINES: [(&str, &str); 3] = [
    ("pinyin", "中文 (Pinyin)"),
    ("mozc", "日本語 (Mozc)"),
    ("hangul", "한국어 (Hangul)"),
];

/// The engines among [`FCITX_ENGINES`] whose `<id>.conf` is in `dir`
/// (`/usr/share/fcitx5/inputmethod`): the packages fcitx5-chinese-addons,
/// fcitx5-mozc and fcitx5-hangul put them there.
fn fcitx_engines(dir: &Path) -> Vec<(String, String)> {
    FCITX_ENGINES
        .iter()
        .filter(|(id, _)| dir.join(format!("{id}.conf")).is_file())
        .map(|(id, label)| (id.to_string(), label.to_string()))
        .collect()
}

/// The language of an m17n table, by its two or three letter code, in its
/// own name: the Indic languages and the Arabic-script ones.
fn m17n_endonym(lang: &str) -> Option<&'static str> {
    Some(match lang {
        "ta" => "தமிழ்",
        "hi" => "हिन्दी",
        "bn" => "বাংলা",
        "gu" => "ગુજરાતી",
        "kn" => "ಕನ್ನಡ",
        "ml" => "മലയാളം",
        "mr" => "मराठी",
        "ne" => "नेपाली",
        "or" => "ଓଡ଼ିଆ",
        "pa" => "ਪੰਜਾਬੀ",
        "te" => "తెలుగు",
        "sa" => "संस्कृतम्",
        "ar" => "العربية",
        "ur" => "اردو",
        "fa" => "فارسی",
        _ => return None,
    })
}

/// The installed input methods from the m17n tables for the Indic languages
/// and Arabic: `ta-phonetic.mim` is `m17n_ta_phonetic`, shown
/// "தமிழ் (phonetic)".
fn m17n_methods(dir: &Path) -> Vec<(String, String)> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    let mut out = Vec::new();
    for file in names {
        let Some(stem) = file.strip_suffix(".mim") else {
            continue;
        };
        let Some((lang, name)) = stem.split_once('-') else {
            continue;
        };
        let Some(endonym) = m17n_endonym(lang) else {
            continue;
        };
        let plain = |s: &str| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        };
        if !plain(name) {
            continue;
        }
        out.push((
            format!("m17n_{lang}_{}", name.replace('-', "_")),
            format!("{endonym} ({})", clean_label(name, 40)),
        ));
    }
    out
}

fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

async fn accounts_user(conn: &Connection) -> Result<Proxy<'static>, String> {
    let uid = std::fs::metadata("/proc/self")
        .map(|m| i64::from(m.uid()))
        .map_err(|_| NO_ACCOUNTS.to_owned())?;
    let manager = Proxy::new(conn, ACCOUNTS, ACCOUNTS_PATH, ACCOUNTS)
        .await
        .map_err(|_| NO_ACCOUNTS.to_owned())?;
    let path: zbus::OwnedObjectPath = manager
        .call("FindUserById", &(uid,))
        .await
        .map_err(|_| NO_ACCOUNTS.to_owned())?;
    Proxy::new(conn, ACCOUNTS, path.into_inner(), ACCOUNTS_USER)
        .await
        .map_err(|_| NO_ACCOUNTS.to_owned())
}

/// The account's language, or the session's `LANG` when the service can't say.
async fn current_language() -> String {
    let from_account = async {
        let conn = Connection::system().await.ok()?;
        let user = accounts_user(&conn).await.ok()?;
        user.get_property::<String>("Language").await.ok()
    }
    .await
    .filter(|s| !s.is_empty());
    from_account
        .or_else(|| {
            std::env::var("LANG")
                .ok()
                .filter(|s| !s.is_empty() && s != "C")
        })
        .unwrap_or_default()
}

impl Language {
    pub fn production() -> Language {
        Language {
            evdev_xml: PathBuf::from(EVDEV_XML),
            fcitx_bin: PathBuf::from(FCITX_BIN),
            m17n_dir: PathBuf::from(M17N_DIR),
            fcitx_im_dir: PathBuf::from(FCITX_IM_DIR),
            fcitx_profile: gio::glib::user_config_dir().join("fcitx5").join("profile"),
            package_dir: PathBuf::from(PACKAGE_DIR),
            user_dir: pikko_session::compose::user_config_dir(),
            runtime_dir: std::env::var_os("XDG_RUNTIME_DIR")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute()),
        }
    }

    fn installed(&self) -> Vec<Locale> {
        parse_locale_a(&locale_a())
    }

    fn layout_choices(&self) -> Vec<LayoutChoice> {
        let Some(xml) = read_capped(&self.evdev_xml) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for l in layouts(&xml) {
            let name = clean_label(&l.description, 60);
            out.push(LayoutChoice {
                id: l.name.clone(),
                label: name.clone(),
            });
            for v in &l.variants {
                out.push(LayoutChoice {
                    id: format!("{}+{}", l.name, v.name),
                    label: format!("{name}: {}", clean_label(&v.description, 60)),
                });
            }
        }
        out
    }

    fn fcitx5_installed(&self) -> bool {
        is_executable(&self.fcitx_bin)
    }

    /// The input methods that can be chosen: none without fcitx5.
    fn im_choices(&self) -> Vec<(String, String)> {
        if self.fcitx5_installed() {
            let mut all = fcitx_engines(&self.fcitx_im_dir);
            all.extend(m17n_methods(&self.m17n_dir));
            all
        } else {
            Vec::new()
        }
    }

    fn chosen_ims(&self) -> Vec<String> {
        read_capped(&self.fcitx_profile)
            .map(|t| parse_profile(&t))
            .unwrap_or_default()
    }

    async fn info(&self, prefs: &Prefs) -> Result<Value, String> {
        let installed = self.installed();
        let mut languages: Vec<LangChoice> = Vec::new();
        for l in &installed {
            if !languages
                .iter()
                .any(|c| c.code.starts_with(&format!("{}_", l.language)))
            {
                languages.push(LangChoice {
                    code: l.code.clone(),
                    endonym: l.endonym.clone(),
                });
            }
        }
        let regions: Vec<LangChoice> = installed
            .iter()
            .map(|l| LangChoice {
                code: l.code.clone(),
                endonym: format!("{} ({})", l.endonym, region_country(&l.code)),
            })
            .collect();
        let language = language_entry(&languages, &current_language().await);
        let region = match prefs.get(PrefKey::Region) {
            Ok(PrefValue::Str(s)) => s,
            _ => String::new(),
        };
        let f = samples_now(&region);
        let chosen = self.chosen_ims();
        let reply = LangInfoReply {
            languages,
            language,
            regions,
            region,
            formats_preview: LangFormats {
                number: f.number,
                money: f.money,
                date: f.date,
                time: f.time,
            },
            layouts: read_sources()
                .into_iter()
                .filter_map(|s| match s {
                    Source::Xkb(id) => Some(LangSource {
                        kind: LangSourceKind::Xkb,
                        id,
                    }),
                    Source::Ibus(_) => None,
                })
                .collect(),
            available_layouts: self.layout_choices(),
            ims: self
                .im_choices()
                .into_iter()
                .map(|(id, label)| ImChoice {
                    on: chosen.contains(&id),
                    id,
                    label,
                })
                .collect(),
            fcitx5_installed: self.fcitx5_installed(),
        };
        serde_json::to_value(reply).map_err(|_| FAILED.to_owned())
    }

    /// `LangInfo`.
    pub async fn info_call(&self, prefs: &Prefs) -> Result<Value, String> {
        self.info(prefs).await
    }

    /// `LangSetLanguage`: the person's own account only.
    pub async fn set_language(&self, prefs: &Prefs, locale: &str) -> Result<Value, String> {
        if !self.installed().iter().any(|l| l.code == locale) {
            return Err(NOT_A_LANGUAGE.to_owned());
        }
        let conn = Connection::system()
            .await
            .map_err(|_| NO_ACCOUNTS.to_owned())?;
        let user = accounts_user(&conn).await?;
        let set: Result<(), zbus::Error> = user.call("SetLanguage", &(locale,)).await;
        set.map_err(|e| {
            eprintln!("pikko-settings: SetLanguage failed: {e}");
            NO_ACCOUNTS.to_owned()
        })?;
        self.info(prefs).await
    }

    /// `LangSetRegion`.
    pub async fn set_region(&self, prefs: &Prefs, locale: &str) -> Result<Value, String> {
        if !self.installed().iter().any(|l| l.code == locale) {
            return Err(NOT_A_LANGUAGE.to_owned());
        }
        prefs
            .set(PrefKey::Region, PrefValue::Str(locale.to_owned()))
            .map_err(|e| e.to_string())?;
        self.info(prefs).await
    }

    /// `LangSetLayouts`.
    pub async fn set_layouts(
        &self,
        prefs: &Prefs,
        sources: &[LangSource],
    ) -> Result<Value, String> {
        let offered = self.layout_choices();
        if offered.is_empty() {
            return Err(NO_LAYOUTS.to_owned());
        }
        if sources.is_empty() {
            return Err(NEED_ONE.to_owned());
        }
        if sources.len() > MAX_LAYOUTS {
            return Err(NOT_A_LAYOUT.to_owned());
        }
        let mut ids: Vec<String> = Vec::new();
        for s in sources {
            if s.kind != LangSourceKind::Xkb || !offered.iter().any(|o| o.id == s.id) {
                return Err(NOT_A_LAYOUT.to_owned());
            }
            if !ids.contains(&s.id) {
                ids.push(s.id.clone());
            }
        }
        // Sources the system keeps (not layouts) stay where they are, after.
        let kept: Vec<Source> = read_sources()
            .into_iter()
            .filter(|s| matches!(s, Source::Ibus(_)))
            .collect();
        let mut all: Vec<Source> = ids.iter().cloned().map(Source::Xkb).collect();
        all.extend(kept);
        let value = sources_to_gvariant(&all);
        // A new list starts from its first layout: the menu bar's picker
        // (which may have moved the start) is reset before the list changes,
        // so the shell reads the reset when it sees the list.
        if let Some(runtime) = &self.runtime_dir {
            let _ = pikko_session::compose::set_layout_first(runtime, 0);
        }
        let wrote = set_sources(&value);
        if !wrote {
            return Err(FAILED.to_owned());
        }
        // Live: compose the labwc folder again (it carries the layouts) and reload.
        let applied = match (&self.user_dir, &self.runtime_dir) {
            (Some(u), Some(r)) => compose_and_reload(&self.package_dir, u, r),
            _ => Err(NOT_APPLIED.to_owned()),
        };
        // The input-method profile keeps the first layout as its keyboard.
        if !self.chosen_ims().is_empty() {
            let _ = self.write_profile(&self.chosen_ims(), &ids[0]);
        }
        applied.map_err(|_| NOT_APPLIED.to_owned())?;
        self.info(prefs).await
    }

    fn write_profile(&self, ims: &[String], first_layout: &str) -> Result<(), String> {
        use std::io::Write;
        let dir = self
            .fcitx_profile
            .parent()
            .ok_or_else(|| FAILED.to_owned())?;
        std::fs::create_dir_all(dir).map_err(|_| FAILED.to_owned())?;
        if self.fcitx_profile.exists() {
            let backup = dir.join("profile.before-pikko");
            if !backup.exists() {
                let _ = std::fs::copy(&self.fcitx_profile, &backup);
            }
        }
        let text = profile(ims, &fcitx_layout(first_layout));
        let tmp = dir.join(".profile.pikko-new");
        let result = (|| {
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            std::fs::rename(&tmp, &self.fcitx_profile)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
            return Err(FAILED.to_owned());
        }
        Ok(())
    }

    /// `LangSetIms`: only installed ids; none turns the unit off.
    pub async fn set_ims(&self, prefs: &Prefs, ids: &[String]) -> Result<Value, String> {
        if !ids.is_empty() && !self.fcitx5_installed() {
            return Err(NO_FCITX.to_owned());
        }
        let installed = self.im_choices();
        if !ids_unique_ok(ids) || ids.iter().any(|i| !installed.iter().any(|(k, _)| k == i)) {
            return Err(NOT_AN_IM.to_owned());
        }
        let first = read_sources()
            .into_iter()
            .find_map(|s| match s {
                Source::Xkb(id) => Some(id),
                Source::Ibus(_) => None,
            })
            .unwrap_or_else(|| "us".to_owned());
        self.write_profile(ids, &first)?;
        prefs
            .set(PrefKey::Fcitx5, PrefValue::Bool(!ids.is_empty()))
            .map_err(|e| e.to_string())?;
        self.info(prefs).await
    }
}

/// `gsettings set org.gnome.desktop.input-sources sources VALUE` (fixed argv;
/// the value was built from checked ids).
fn set_sources(value: &str) -> bool {
    Command::new(GSETTINGS)
        .args(["set", INPUT_SCHEMA, "sources", value])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}
