//! Plutos's own reading of how risky a named action is, from its words.
//! agentd judges with it and the helper checks again with it just before
//! the app is asked, so both read the same words the same way.

use std::sync::LazyLock;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::risk_words::{ALONE, FIRST, PHRASES, SPACED, UNSPACED, WHOLE, Words};
use crate::{Node, Risk, Role};

/// Words that spend money.
const SPEND: &[&str] = &["buy", "pay", "order", "transfer", "purchase", "checkout"];
/// Words that delete.
const DELETE: &[&str] = &[
    "delete",
    "remove",
    "erase",
    "format",
    "uninstall",
    "discard",
    "trash",
];
/// Words that send something to someone, or make it public.
const SEND: &[&str] = &[
    "send", "post", "publish", "confirm", "submit", "accept", "agree", "reply", "forward", "share",
    "upload", "invite",
];

/// Plutos's own reading of how risky an action is, from its words: the
/// verb's id, its label and the node's name, whatever the app says. The
/// highest it finds wins; none found is read.
///
/// Words are whole words, in any case: anything but a letter or digit
/// splits them (`mail.send`, `place_order`), and so does a capital after a
/// small letter (`sendNow`) or a capital that starts a word after capitals
/// (`HTTPSend`). "Sender" is not "send".
///
/// Each text is read as the wire carries it ([`wire_text`]), so agentd, which
/// reads strings off the wire, and the helper, which holds the apps' own,
/// read the same words.
///
/// Words in other languages count too ([`risk_in_other_languages`]).
pub fn plutos_risk(verb_id: &str, label: &str, name: &str) -> Risk {
    let mut risk = Risk::Read;
    for text in [verb_id, label, name] {
        let text = wire_text(text);
        risk = risk.max(risk_in_other_languages(text));
        for w in words(text, false) {
            let found = if SPEND.contains(&w.as_str()) {
                Risk::Spend
            } else if DELETE.contains(&w.as_str()) {
                Risk::Delete
            } else if SEND.contains(&w.as_str()) {
                Risk::Send
            } else {
                continue;
            };
            risk = risk.max(found);
        }
    }
    risk
}

/// How risky `text`, a button's label, is from its words in the languages
/// of `risk_words.rs` (not English): whole words where a language has
/// spaces between them; whole labels and listed phrases where it hasn't;
/// "confirm" words only as the whole label. The highest wins; none is read.
pub fn risk_in_other_languages(text: &str) -> Risk {
    reading(text, true)
}

/// As [`risk_in_other_languages`] for text that isn't one button's label,
/// such as a window title: only the words of languages with spaces count.
pub fn risk_in_spaced_languages(text: &str) -> Risk {
    reading(text, false)
}

fn reading(text: &str, label: bool) -> Risk {
    let found = |lists: &[(String, Risk)], has: &dyn Fn(&str) -> bool| {
        lists
            .iter()
            .filter(|(w, _)| has(w))
            .map(|(_, r)| *r)
            .max()
            .unwrap_or(Risk::Read)
    };
    let l = &*LISTS;
    let mut words: Vec<String> = words(text, true).iter().map(|w| fold(w)).collect();
    // Every word between spaces, so a phrase is found whole; a stem ends
    // without one.
    let spaced = format!(" {} ", words.join(" "));
    let risk = found(&l.spaced, &|w| spaced.contains(w));
    if !label {
        return risk;
    }
    // A menu key after the label ("削除(D)") isn't part of it.
    if words.len() > 1 && words.last().is_some_and(|w| w.chars().count() == 1) {
        words.pop();
    }
    let whole = words.join(" ");
    let mut named = words.iter().filter(|w| w.contains(char::is_alphabetic));
    let (first, second) = (named.next(), named.next());
    // The label's verb where its language puts it: last in Japanese and
    // Korean, its polite and question endings aside ("ファイルを削除",
    // "그룹 삭제하기"), first in Chinese and Thai ("删除文件"). Never in the
    // middle, where it is part of a noun ("注文履歴").
    let verb_last = strip_endings(&whole);
    let verb_first = whole.strip_prefix('要').unwrap_or(&whole);
    risk.max(found(&l.whole, &|w| whole == w))
        .max(found(&l.last, &|w| verb_last.ends_with(w)))
        .max(found(&l.first_verb, &|w| verb_first.starts_with(w)))
        .max(found(&l.zh_last, &|w| verb_last.ends_with(w)))
        .max(found(&l.phrases, &|w| whole.contains(w)))
        .max(found(&l.first, &|w| first.is_some_and(|f| f == w)))
        .max(found(&l.alone, &|w| {
            second.is_none() && first.is_some_and(|f| f == w)
        }))
}

/// `label` without the Japanese and Korean endings that make a verb polite
/// or a question ("削除しますか", "삭제하시겠습니까"). Endings that say it
/// is done or under way ("削除しました") stay: then it isn't a button.
fn strip_endings(label: &str) -> &str {
    const ENDINGS: [&str; 12] = [
        "吗",
        "してください",
        "しますか",
        "します",
        "する",
        "하시겠습니까",
        "할까요",
        "합니다",
        "하세요",
        "하기",
        "해요",
        "해",
    ];
    ENDINGS
        .iter()
        .find_map(|e| label.strip_suffix(e))
        .unwrap_or(label)
}

/// The words of `risk_words.rs`, folded as the text is.
struct Lists {
    /// " word " (or " stem" for a stem).
    spaced: Vec<(String, Risk)>,
    /// Whole labels: the unspaced languages' words and "confirm" words.
    whole: Vec<(String, Risk)>,
    /// Verbs that end a label (Japanese, Korean) or start one (Chinese, Thai).
    last: Vec<(String, Risk)>,
    first_verb: Vec<(String, Risk)>,
    /// Chinese verbs end a label too ("从分组中移除").
    zh_last: Vec<(String, Risk)>,
    phrases: Vec<(String, Risk)>,
    first: Vec<(String, Risk)>,
    alone: Vec<(String, Risk)>,
}

static LISTS: LazyLock<Lists> = LazyLock::new(|| {
    fn list<'a>(all: impl IntoIterator<Item = &'a Words>) -> Vec<(String, Risk)> {
        all.into_iter()
            .flat_map(|of| of.iter().zip([Risk::Spend, Risk::Delete, Risk::Send]))
            .flat_map(|(words, risk)| words.split('|').map(move |w| (fold(w), risk)))
            .filter(|(w, _)| !w.is_empty())
            .collect()
    }
    let mut spaced = list(SPACED.iter().map(|(_, w)| w));
    for (w, _) in &mut spaced {
        *w = match w.strip_suffix('*') {
            Some(stem) => format!(" {stem}"),
            None => format!(" {w} "),
        };
    }
    let mut whole = Vec::new();
    let mut last = Vec::new();
    let mut first_verb = Vec::new();
    let mut zh_last = Vec::new();
    for (lang, of) in UNSPACED {
        let place = if matches!(*lang, "ja" | "ko") {
            &mut last
        } else {
            &mut first_verb
        };
        place.extend(list([of]));
        if *lang == "zh" {
            zh_last.extend(list([of]));
        }
        whole.extend(list([of]));
    }
    whole.extend(list([&WHOLE]));
    Lists {
        spaced,
        whole,
        last,
        first_verb,
        zh_last,
        phrases: list([&PHRASES]),
        first: list([&FIRST]),
        alone: list([&ALONE]),
    }
});

/// Small letters with their accents joined to them (some apps write
/// Vietnamese with the tone mark apart), and one i for Turkish's two, so
/// "SATIN AL" and "Satın al" are the same.
fn fold(s: &str) -> String {
    s.to_lowercase()
        .nfc()
        .filter(|c| *c != '\u{307}')
        .map(|c| if c == 'ı' { 'i' } else { c })
        .collect()
}

/// `s` as the wire carries it: at most [`pap_schema::MAX_STRING_BYTES`],
/// cut at a character boundary (as the string table cuts every string).
pub fn wire_text(s: &str) -> &str {
    let max = pap_schema::MAX_STRING_BYTES;
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// The node name [`plutos_risk`] reads for an action on the last node of
/// `path` (the desktop tree, root first): that node's own name, but never a
/// window's. A window under the desktop is named by its title, which the
/// compositor gives and which names the whole window (often a document),
/// so it says nothing about one action. agentd and the helper both judge
/// with this rule, on the tree the model saw, so they read the same words.
pub fn risk_name<'a>(path: &[&'a Node]) -> &'a str {
    match path {
        [_, w] if w.role == Role::Window => "",
        [.., n] => n.name.as_str(),
        [] => "",
    }
}

/// `text`'s words, in small letters. With `marks`, a combining mark is part
/// of its word (Hindi and Bengali can't be written without them).
fn words(text: &str, marks: bool) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut word = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if !(c.is_alphanumeric() || marks && is_combining_mark(c)) {
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            continue;
        }
        if c.is_uppercase() && !word.is_empty() {
            let prev = chars[i - 1];
            let next_small = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            // sendNow, mail2Send; HTTPSend (the S starts "Send").
            if prev.is_lowercase() || prev.is_numeric() || (prev.is_uppercase() && next_small) {
                out.push(std::mem::take(&mut word));
            }
        }
        word.extend(c.to_lowercase());
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}
