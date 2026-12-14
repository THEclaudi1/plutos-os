//! Ten documents, each modelled on an everyday real-world one (all text is original, CC0).

use crate::{Sample, asset, doc_sample, rb, runs};
use pikko_doc::{Align, AssetId, Block, Document, FORMAT_VERSION, Font, Page, Run};
use std::collections::BTreeMap;

type Assets = BTreeMap<AssetId, Vec<u8>>;

fn h(level: u8, t: &str) -> Block {
    Block::Heading {
        level,
        runs: runs(t),
    }
}
fn p(t: &str) -> Block {
    pa(Align::Left, t)
}
fn pa(align: Align, t: &str) -> Block {
    Block::Paragraph {
        align,
        runs: vec![Run {
            font: Some(Font::Calibri),
            size_pt: Some(11),
            ..Run::plain(t)
        }],
    }
}
fn pb(t: &str) -> Block {
    Block::Paragraph {
        align: Align::Left,
        runs: vec![rb(t)],
    }
}
fn list(ordered: bool, items: &[&str]) -> Block {
    Block::List {
        ordered,
        items: items.iter().map(|i| runs(i)).collect(),
    }
}
fn table(header_rows: u8, rows: &[&[&str]]) -> Block {
    Block::Table {
        header_rows,
        rows: rows
            .iter()
            .map(|r| r.iter().map(|c| runs(c)).collect())
            .collect(),
    }
}
fn make(title: &str, page: Page, blocks: Vec<Block>) -> Document {
    Document {
        format_version: FORMAT_VERSION,
        title: title.to_string(),
        page,
        blocks,
    }
}

fn letter() -> Document {
    make(
        "Letter of enquiry",
        Page::Letter,
        vec![
            p("48 Lakeview Road, Coimbatore 641002"),
            p("15 January 2026"),
            p("The Manager, Greenfield Stationers, 12 Market Street, Coimbatore"),
            pb("Subject: Enquiry about bulk prices for exercise books"),
            p("Dear Sir or Madam,"),
            p(
                "I run a small tuition centre with about sixty students. Each term we buy exercise books, pens and geometry boxes, and I would like to know whether you offer a discount on bulk orders.",
            ),
            p(
                "Please send me your current price list for 100-page and 200-page exercise books, together with the smallest order that qualifies for a discount and the usual delivery time.",
            ),
            p(
                "I would be glad to visit your shop next week if that is easier. Thank you for your help.",
            ),
            p("Yours faithfully,"),
            p("Meena Subramanian"),
        ],
    )
}

fn leave_letter() -> Document {
    make(
        "Leave application",
        Page::A4,
        vec![
            p("To,"),
            p("The Principal, Sri Vidya Higher Secondary School, Erode"),
            p("Date: 12 January 2026"),
            pb("Subject: Application for three days of leave"),
            p("Respected Madam,"),
            p(
                "I am the mother of Kavin of class 8-B. He has a high fever and the doctor has advised rest for three days, from 13 January to 15 January 2026.",
            ),
            p(
                "I kindly request you to grant him leave for these days. A copy of the doctor's note is attached. He will complete the missed lessons after he returns.",
            ),
            p("Thank you for your kind consideration."),
            p("Yours obediently,"),
            p("Lakshmi Rajan"),
        ],
    )
}

fn invoice() -> Document {
    make(
        "Invoice",
        Page::A4,
        vec![
            h(1, "Invoice 2026-0042"),
            p("Sree Murugan Printers, 7 Temple Road, Tiruppur. GSTIN 33AAAAA0000A1Z5."),
            p("Billed to: Kaveri Textiles, 21 Mill Street, Tiruppur. Date: 15 January 2026."),
            table(
                1,
                &[
                    &["Item", "Quantity", "Rate", "Amount"],
                    &["Visiting cards, matt", "500", "₹2.40", "₹1,200.00"],
                    &["Letterheads, A4", "250", "₹6.00", "₹1,500.00"],
                    &["Brochures, folded", "300", "₹18.00", "₹5,400.00"],
                    &["Delivery", "1", "₹300.00", "₹300.00"],
                ],
            ),
            table(
                0,
                &[
                    &["Subtotal", "₹8,400.00"],
                    &["GST at 18 percent", "₹1,512.00"],
                    &["Total due", "₹9,912.00"],
                ],
            ),
            p(
                "Payment is due within fifteen days. Bank transfer details are on the back of the delivery slip.",
            ),
        ],
    )
}

fn cv() -> Document {
    make(
        "Curriculum vitae",
        Page::A4,
        vec![
            h(1, "Priya Natarajan"),
            p("Chennai | priya.example@example.org | 98400 00000"),
            h(2, "Profile"),
            p(
                "Accountant with six years of experience in small business bookkeeping, GST returns and monthly reporting.",
            ),
            h(2, "Experience"),
            h(3, "Senior Accountant, Anand Traders (2022 to 2026)"),
            list(
                false,
                &[
                    "Prepared monthly GST returns without a single late filing.",
                    "Moved the ledgers from paper to a spreadsheet system.",
                    "Trained two junior staff in bank reconciliation.",
                ],
            ),
            h(3, "Accounts Assistant, Lakshmi Stores (2019 to 2022)"),
            list(
                false,
                &[
                    "Recorded daily sales and purchases.",
                    "Followed up on overdue customer payments.",
                ],
            ),
            h(2, "Skills"),
            list(
                false,
                &[
                    "Spreadsheets and basic formulas",
                    "GST filing",
                    "Tamil and English, spoken and written",
                ],
            ),
            h(2, "Education"),
            table(
                1,
                &[
                    &["Year", "Course", "Institution"],
                    &["2019", "B.Com", "Ethiraj College for Women"],
                    &["2017", "Higher secondary", "Sri Sarada Vidyalaya"],
                ],
            ),
        ],
    )
}

fn report() -> Document {
    let sections = [
        (
            "Water use",
            "Water use in the three blocks rose by about four percent over the year, mostly in the summer months. The pumps in block B ran longer than planned because a float switch stuck twice.",
        ),
        (
            "Electricity",
            "The common-area lights were changed to LED fittings in March. Monthly consumption fell from 1,850 units to 1,420 units, and the saving paid back the cost of the fittings in eight months.",
        ),
        (
            "Waste",
            "Dry waste is now collected on Tuesdays and Fridays, wet waste daily. The compost pit handled about two thirds of the wet waste. The rest was taken away by the municipal truck.",
        ),
        (
            "Security",
            "Two gate cameras were added. The visitor register was kept on paper for nine months, and the committee proposes to move it to a simple electronic list.",
        ),
        (
            "Maintenance",
            "The lift in block A was serviced four times. Painting of the stairwells is planned for the next dry season, subject to the quotes received.",
        ),
    ];
    let mut b = vec![
        h(1, "Annual report of the residents committee"),
        p(
            "This report covers the twelve months ending 31 December 2025. It is written for the general meeting and lists what was done, what it cost and what is proposed.",
        ),
    ];
    for (i, (name, text)) in sections.iter().enumerate() {
        b.push(h(2, &format!("{}. {}", i + 1, name)));
        b.push(p(text));
        b.push(p("The committee reviewed the figures every quarter and recorded each decision in the minutes book, which any resident may read on request."));
        b.push(list(
            true,
            &[
                "Review the quarterly figures.",
                "Agree one improvement for the coming quarter.",
                "Report back at the next meeting.",
            ],
        ));
        if i % 2 == 0 {
            b.push(table(
                1,
                &[
                    &["Quarter", "Planned", "Actual"],
                    &["First", "₹42,000", "₹39,500"],
                    &["Second", "₹45,000", "₹47,200"],
                    &["Third", "₹45,000", "₹44,100"],
                    &["Fourth", "₹48,000", "₹49,800"],
                ],
            ));
        }
        if i < sections.len() - 1 {
            b.push(Block::PageBreak);
        }
    }
    b.push(h(2, "Summary of spending"));
    b.push(table(
        1,
        &[
            &["Area", "Spent"],
            &["Water", "₹1,86,000"],
            &["Electricity", "₹1,42,000"],
            &["Waste", "₹96,000"],
            &["Security", "₹2,40,000"],
            &["Maintenance", "₹3,10,000"],
        ],
    ));
    make("Annual report", Page::A4, b)
}

fn meeting_notes() -> Document {
    make(
        "Meeting notes",
        Page::A4,
        vec![
            h(1, "Weekly planning meeting, 12 January 2026"),
            p("Present: Anand, Divya, Karthik, Shanthi. Apologies: Ravi."),
            h(2, "Agenda"),
            list(
                true,
                &[
                    "Last week's follow-ups",
                    "Stock and orders",
                    "Festival season plan",
                    "Any other business",
                ],
            ),
            h(2, "Discussion"),
            list(
                false,
                &[
                    "Last week's delivery delay was caused by a wrong address on the order.",
                    "Stock of notebooks is low; a new order is needed before the 20th.",
                    "Pongal offers will start on the 10th and run for one week.",
                    "The shop sign needs repair before the festival.",
                ],
            ),
            h(2, "Actions"),
            table(
                1,
                &[
                    &["Action", "Owner", "Due"],
                    &["Place the notebook order", "Divya", "16 January"],
                    &["Get a quote for the sign", "Karthik", "14 January"],
                    &["Write the offer notice", "Shanthi", "9 January"],
                ],
            ),
            p("Next meeting: Monday, 19 January 2026, at 10 in the morning."),
        ],
    )
}

fn circular() -> Document {
    make(
        "School circular",
        Page::A4,
        vec![
            pa(Align::Center, "Sri Vidya Higher Secondary School, Erode"),
            h(1, "Circular on the annual day"),
            p("Circular number 14/2026. Date: 20 January 2026."),
            p(
                "Dear parents, the annual day of our school will be held on Saturday, 7 February 2026, at 4 in the afternoon in the school hall. Parents and guardians are warmly invited.",
            ),
            h(2, "Please note"),
            list(
                false,
                &[
                    "Students taking part must reach school by 2 in the afternoon.",
                    "Costumes should be simple and ready by 31 January.",
                    "Rehearsals will be held after school from 27 January to 6 February.",
                    "Seating is limited to two guests for each student.",
                ],
            ),
            p("Kindly sign and return the slip below by 28 January."),
            pa(Align::Right, "Principal"),
        ],
    )
}

fn tamil_letter() -> Document {
    make(
        "தமிழ் கடிதம்",
        Page::A4,
        vec![
            p("கோயம்புத்தூர், 5 ஜனவரி 2026"),
            p("அன்புள்ள நண்பர் முருகனுக்கு,"),
            p(
                "வணக்கம். நீங்களும் உங்கள் குடும்பத்தினரும் நலமாக இருப்பீர்கள் என்று நம்புகிறேன். நான் இங்கே நலமாக இருக்கிறேன்.",
            ),
            p(
                "இந்த ஆண்டு பொங்கல் திருநாளை உங்களுடன் கொண்டாட விரும்புகிறேன். ஜனவரி பதினான்காம் தேதி காலை கோயம்புத்தூரிலிருந்து புறப்பட்டு மாலையில் உங்கள் ஊருக்கு வந்து சேருவேன்.",
            ),
            p(
                "உங்கள் வீட்டில் தங்குவதற்கு இடம் இருந்தால் தயவுசெய்து தெரிவியுங்கள். இல்லையென்றால் அருகிலுள்ள விடுதியில் தங்கிக் கொள்கிறேன். இருவரும் சேர்ந்து கடற்கரைக்கும் கோயிலுக்கும் செல்லலாம்.",
            ),
            p(
                "உங்கள் அம்மா, அப்பா மற்றும் தங்கைக்கு என் அன்பான வணக்கங்களைத் தெரிவியுங்கள். உங்கள் பதிலுக்காகக் காத்திருக்கிறேன்.",
            ),
            p("இப்படிக்கு,"),
            p("உங்கள் அன்பு நண்பன்,"),
            p("கார்த்திக்"),
        ],
    )
}

fn hindi_notice() -> Document {
    make(
        "हिंदी सूचना",
        Page::A4,
        vec![
            h(1, "सूचना"),
            p("आवासीय कल्याण समिति, ग्रीन पार्क"),
            p("दिनांक: 10 जनवरी 2026"),
            p(
                "सभी निवासियों को सूचित किया जाता है कि पानी की टंकी की सफाई के कारण रविवार, 18 जनवरी 2026 को सुबह 9 बजे से दोपहर 2 बजे तक जल आपूर्ति बंद रहेगी।",
            ),
            p("कृपया आवश्यकता के अनुसार पानी पहले से भरकर रख लें। टैंकर की व्यवस्था मुख्य द्वार के पास की जाएगी।"),
            list(
                false,
                &[
                    "पीने का पानी अलग बर्तन में रखें।",
                    "बच्चों और बुजुर्गों का विशेष ध्यान रखें।",
                    "किसी भी समस्या के लिए कार्यालय में संपर्क करें।",
                ],
            ),
            p("असुविधा के लिए हमें खेद है।"),
            p("सचिव, आवासीय कल्याण समिति"),
        ],
    )
}

fn brochure(assets: &mut Assets) -> Document {
    let mut b = vec![
        h(1, "Nilgiri Hill Stay"),
        p("Six quiet cottages above the tea estates, an hour from Coonoor."),
    ];
    let pics = [
        ("The main cottage at sunrise", 100),
        ("Tea pickers on the lower slope", 70),
        ("The reading room by the fire", 70),
        ("Breakfast on the veranda", 50),
        ("The walking trail to the lake", 70),
        ("Evening mist from the garden", 100),
    ];
    for (i, (alt, pct)) in pics.iter().enumerate() {
        let id = asset(assets, i as u8 + 1, 240, 160);
        b.push(Block::Image {
            asset: id,
            alt: alt.to_string(),
            width_pct: *pct,
        });
        b.push(pa(Align::Center, alt));
        if i == 2 {
            b.push(h(2, "Rooms and rates"));
            b.push(table(
                1,
                &[
                    &["Cottage", "Sleeps", "Per night"],
                    &["Rose", "2", "₹3,800"],
                    &["Cedar", "4", "₹5,600"],
                    &["Oak", "6", "₹7,900"],
                ],
            ));
        }
    }
    b.push(h(2, "Getting here"));
    b.push(p("Take the morning train to Mettupalayam, then a taxi or the hill bus. We can arrange pick-up on request."));
    make("Brochure", Page::A4, b)
}

pub fn all() -> Vec<Sample> {
    let none = || Assets::new();
    let mut brochure_assets = Assets::new();
    let br = brochure(&mut brochure_assets);
    vec![
        doc_sample(1, letter(), none()),
        doc_sample(2, leave_letter(), none()),
        doc_sample(3, invoice(), none()),
        doc_sample(4, cv(), none()),
        doc_sample(5, report(), none()),
        doc_sample(6, meeting_notes(), none()),
        doc_sample(7, circular(), none()),
        doc_sample(8, tamil_letter(), none()),
        doc_sample(9, hindi_notice(), none()),
        doc_sample(10, br, brochure_assets),
    ]
}
