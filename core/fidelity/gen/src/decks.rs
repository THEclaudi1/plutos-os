//! Ten decks, each modelled on an everyday presentation (all content original, CC0).

use crate::{Sample, asset, deck_sample, runs};
use pikko_doc::{AssetId, Deck, FORMAT_VERSION, Layout, Run, Slide, Theme};
use std::collections::BTreeMap;

type Assets = BTreeMap<AssetId, Vec<u8>>;

fn paras(items: &[&str]) -> Vec<Vec<Run>> {
    items.iter().map(|i| runs(i)).collect()
}

fn slide(layout: Layout, title: &str, body: &[&str], right: &[&str], notes: &str) -> Slide {
    Slide {
        layout,
        title: runs(title),
        body: paras(body),
        right: paras(right),
        image: None,
        notes: notes.to_string(),
    }
}

fn deck(title: &str, theme: Theme, slides: Vec<Slide>) -> Deck {
    Deck {
        format_version: FORMAT_VERSION,
        title: title.to_string(),
        theme,
        slides,
    }
}

fn pic(s: &mut Assets, seed: u8, title: &str) -> Slide {
    let mut sl = slide(Layout::Picture, title, &[], &[], "");
    sl.image = Some(asset(s, seed, 320, 200));
    sl
}

pub fn all() -> Vec<Sample> {
    let none = Assets::new;
    let mut v = Vec::new();
    v.push(deck_sample(
        1,
        deck(
            "Welcome",
            Theme::Pikko,
            vec![
                slide(
                    Layout::Title,
                    "Welcome to the new term",
                    &["Class 8 parents meeting"],
                    &[],
                    "",
                ),
                slide(
                    Layout::TitleBody,
                    "What we will cover",
                    &[
                        "Syllabus and exams",
                        "Homework and attendance",
                        "How parents can help",
                    ],
                    &[],
                    "",
                ),
            ],
        ),
        none(),
    ));
    v.push(deck_sample(
        2,
        deck(
            "Choices",
            Theme::Pikko,
            vec![
                slide(
                    Layout::TwoColumn,
                    "Day school or boarding",
                    &["Home every evening", "Lower fees", "Shorter days"],
                    &["Lives at school", "Fixed study hours", "Longer days"],
                    "",
                ),
                slide(
                    Layout::TwoColumn,
                    "Before and after",
                    &["Old library", "Closed on Sundays"],
                    &["New library", "Open every day"],
                    "",
                ),
                slide(
                    Layout::TwoColumn,
                    "Costs and savings",
                    &["Printing", "Postage"],
                    &["Email", "Shared folders"],
                    "",
                ),
            ],
        ),
        none(),
    ));
    v.push(deck_sample(
        3,
        deck(
            "Project plan",
            Theme::Pikko,
            vec![
                slide(
                    Layout::Title,
                    "Village water project",
                    &["Plan for 2026"],
                    &[],
                    "",
                ),
                slide(Layout::Section, "Part one: the problem", &[], &[], ""),
                slide(
                    Layout::TitleBody,
                    "What we found",
                    &["Two wells run dry in summer", "Pipes leak at four joints"],
                    &[],
                    "",
                ),
                slide(Layout::Section, "Part two: the plan", &[], &[], ""),
            ],
        ),
        none(),
    ));
    let mut a = Assets::new();
    let p1 = pic(&mut a, 1, "The old well");
    let p2 = pic(&mut a, 2, "The new tank");
    let p3 = pic(&mut a, 3, "The tap stand");
    v.push(deck_sample(
        4,
        deck("Photos", Theme::Plain, vec![p1, p2, p3]),
        a,
    ));
    v.push(deck_sample(
        5,
        deck(
            "Talk with notes",
            Theme::Pikko,
            vec![
                slide(
                    Layout::Title,
                    "Keeping accounts simple",
                    &["A short talk for shop owners"],
                    &[],
                    "Welcome everyone. Keep this to two minutes.",
                ),
                slide(
                    Layout::TitleBody,
                    "Write it down daily",
                    &["Sales", "Purchases", "Cash in hand"],
                    &[],
                    "Ask who keeps a daily book. Show a sample page.",
                ),
                slide(
                    Layout::TitleBody,
                    "Check it weekly",
                    &["Count the cash", "Match the bank entries"],
                    &[],
                    "Stress that ten minutes a week is enough.",
                ),
                slide(
                    Layout::TitleBody,
                    "Questions",
                    &["Ask now or later"],
                    &[],
                    "Leave time for questions.",
                ),
            ],
        ),
        none(),
    ));
    v.push(deck_sample(
        6,
        deck(
            "ஆண்டு விழா",
            Theme::Pikko,
            vec![
                slide(
                    Layout::Title,
                    "நம் பள்ளி ஆண்டு விழா",
                    &["பிப்ரவரி ஏழாம் தேதி"],
                    &[],
                    "",
                ),
                slide(
                    Layout::TitleBody,
                    "நிகழ்ச்சி நிரல்",
                    &["வரவேற்புரை", "கலை நிகழ்ச்சிகள்", "பரிசு வழங்குதல்"],
                    &[],
                    "",
                ),
                slide(
                    Layout::TitleBody,
                    "பரிசுகள்",
                    &["படிப்பில் சிறந்தவர்கள்", "விளையாட்டில் சிறந்தவர்கள்"],
                    &[],
                    "",
                ),
                slide(Layout::Section, "நன்றி", &[], &[], ""),
            ],
        ),
        none(),
    ));
    let long: Vec<Slide> = (1..=40)
        .map(|i| {
            if i == 1 {
                slide(
                    Layout::Title,
                    "Forty slide review",
                    &["Quarterly review"],
                    &[],
                    "",
                )
            } else if i % 10 == 0 {
                slide(Layout::Section, &format!("Part {}", i / 10), &[], &[], "")
            } else {
                slide(
                    Layout::TitleBody,
                    &format!("Point number {i}"),
                    &[
                        &format!("First point on slide {i}"),
                        &format!("Second point on slide {i}"),
                    ],
                    &[],
                    "",
                )
            }
        })
        .collect();
    v.push(deck_sample(
        7,
        deck("Long deck", Theme::Pikko, long),
        none(),
    ));
    v.push(deck_sample(
        8,
        deck(
            "Dark theme",
            Theme::Dark,
            vec![
                slide(
                    Layout::Title,
                    "Night sky club",
                    &["Monthly meeting"],
                    &[],
                    "",
                ),
                slide(
                    Layout::TitleBody,
                    "This month",
                    &["Jupiter at dusk", "Meteor shower on the 14th"],
                    &[],
                    "",
                ),
                slide(
                    Layout::TwoColumn,
                    "Gear",
                    &["Binoculars", "Red torch"],
                    &["Star chart", "Warm clothes"],
                    "",
                ),
                slide(Layout::Section, "Observing session", &[], &[], ""),
                slide(Layout::TitleBody, "Next time", &["Bring a friend"], &[], ""),
            ],
        ),
        none(),
    ));
    v.push(deck_sample(
        9,
        deck(
            "Plain theme",
            Theme::Plain,
            vec![
                slide(
                    Layout::Title,
                    "Office move",
                    &["What changes on Monday"],
                    &[],
                    "",
                ),
                slide(
                    Layout::TitleBody,
                    "Timeline",
                    &[
                        "Boxes packed by Friday",
                        "Move on Saturday",
                        "Open on Monday",
                    ],
                    &[],
                    "",
                ),
                slide(
                    Layout::TwoColumn,
                    "Old and new",
                    &["Old: second floor"],
                    &["New: ground floor"],
                    "",
                ),
                slide(Layout::Section, "Questions", &[], &[], ""),
                slide(
                    Layout::TitleBody,
                    "Contacts",
                    &["Front desk", "Facilities team"],
                    &[],
                    "",
                ),
            ],
        ),
        none(),
    ));
    v.push(deck_sample(
        10,
        deck(
            "One slide",
            Theme::Pikko,
            vec![slide(
                Layout::TitleBody,
                "Thank you",
                &["Questions are welcome"],
                &[],
                "",
            )],
        ),
        none(),
    ));
    v
}
