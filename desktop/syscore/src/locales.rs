//! Installed UI languages from `locale -a`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locale {
    pub code: String,
    pub language: String,
    pub endonym: String,
}

const ENDONYMS: &[(&str, &str)] = &[
    ("en", "English"),
    ("ta", "தமிழ்"),
    ("hi", "हिन्दी"),
    ("te", "తెలుగు"),
    ("kn", "ಕನ್ನಡ"),
    ("ml", "മലയാളം"),
    ("mr", "मराठी"),
    ("bn", "বাংলা"),
    ("gu", "ગુજરાતી"),
    ("pa", "ਪੰਜਾਬੀ"),
    ("ur", "اردو"),
    ("ne", "नेपाली"),
    ("es", "Español"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("it", "Italiano"),
    ("pt", "Português"),
    ("nl", "Nederlands"),
    ("sv", "Svenska"),
    ("da", "Dansk"),
    ("nb", "Norsk bokmål"),
    ("fi", "Suomi"),
    ("pl", "Polski"),
    ("cs", "Čeština"),
    ("ru", "Русский"),
    ("uk", "Українська"),
    ("el", "Ελληνικά"),
    ("tr", "Türkçe"),
    ("ar", "العربية"),
    ("he", "עברית"),
    ("fa", "فارسی"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("zh", "中文"),
    ("th", "ไทย"),
    ("vi", "Tiếng Việt"),
    ("id", "Bahasa Indonesia"),
];

pub fn parse_locale_a(out: &str) -> Vec<Locale> {
    let mut seen: Vec<String> = Vec::new();
    let mut res = Vec::new();
    for line in out.lines().map(str::trim) {
        let Some((base, enc)) = line.split_once('.') else {
            continue;
        };
        if !enc.eq_ignore_ascii_case("utf8") && !enc.eq_ignore_ascii_case("utf-8") {
            continue;
        }
        let Some((lang, region)) = base.split_once('_') else {
            continue;
        };
        if lang.is_empty() || region.is_empty() || !lang.chars().all(|c| c.is_ascii_lowercase()) {
            continue;
        }
        if seen.iter().any(|b| b == base) {
            continue;
        }
        seen.push(base.to_string());
        let endonym = ENDONYMS
            .iter()
            .find(|(c, _)| *c == lang)
            .map_or(lang, |(_, n)| n);
        res.push(Locale {
            code: format!("{base}.UTF-8"),
            language: lang.to_string(),
            endonym: endonym.to_string(),
        });
    }
    res
}
