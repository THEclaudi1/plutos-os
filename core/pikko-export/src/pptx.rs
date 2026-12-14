//! PowerPoint export, written by hand on `zip`.
//!
//! One slide master and five slide layouts (Title, TitleBody, TwoColumn, Section, Picture), three
//! themes (Pikko, Plain, Dark), a notes master with one notes slide per slide that has notes, and
//! pictures with alt text. Text lives in real placeholders, so editing the file in PowerPoint or
//! OnlyOffice keeps the layout. Runs with Tamil or Devanagari text carry a complex-script font
//! (`a:cs`) and a language tag on `a:rPr`.
//!
//! Output is byte-for-byte the same for the same deck: fixed part order, no clock reads.

use crate::docx::{complex_lang, font_name, image_info};
use crate::{CT_CORE, ExportError, Package, core_props, esc, root_rels};
use pikko_doc::{AssetId, Body, Container, Layout, Run, Slide, Theme};
use std::collections::BTreeMap;

const NS: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const CT: &str = "application/vnd.openxmlformats-officedocument";

const SLIDE_W: i64 = 12_192_000;
const SLIDE_H: i64 = 6_858_000;

/// (x, y, cx, cy) in EMU.
type Rect = (i64, i64, i64, i64);

const TITLE_BOX: Rect = (609_600, 365_760, 10_972_800, 1_143_000);
const BODY_BOX: Rect = (609_600, 1_600_200, 10_972_800, 4_525_963);
const LEFT_BOX: Rect = (609_600, 1_600_200, 5_384_800, 4_525_963);
const RIGHT_BOX: Rect = (6_197_600, 1_600_200, 5_384_800, 4_525_963);
const PIC_BOX: Rect = (609_600, 1_600_200, 6_400_800, 4_525_963);
const CAPTION_BOX: Rect = (7_239_000, 1_600_200, 4_343_400, 4_525_963);
const CTR_TITLE_BOX: Rect = (914_400, 1_997_075, 10_363_200, 1_470_025);
const SUBTITLE_BOX: Rect = (1_828_800, 3_602_038, 8_534_400, 1_752_600);
const SECTION_TITLE_BOX: Rect = (914_400, 2_286_000, 10_363_200, 1_500_000);
const SECTION_BODY_BOX: Rect = (914_400, 3_886_200, 10_363_200, 1_500_000);
/// Where a picture goes on a slide whose layout has no picture placeholder.
const FREE_PIC_BOX: Rect = (8_229_600, 3_886_200, 3_352_800, 2_240_000);

struct Palette {
    name: &'static str,
    dk1: &'static str,
    lt1: &'static str,
    dk2: &'static str,
    lt2: &'static str,
    accents: [&'static str; 6],
    hlink: &'static str,
    fol: &'static str,
}

fn palette(t: Theme) -> Palette {
    match t {
        Theme::Pikko => Palette {
            name: "Pikko",
            dk1: "0B1520",
            lt1: "FFFFFF",
            dk2: "1F3347",
            lt2: "EAF0F5",
            accents: ["FF8A66", "9FD3FF", "FFE2BE", "5B7A99", "E0644A", "6FA8DC"],
            hlink: "1F6FB5",
            fol: "6B5B95",
        },
        Theme::Plain => Palette {
            name: "Plain",
            dk1: "000000",
            lt1: "FFFFFF",
            dk2: "44546A",
            lt2: "E7E6E6",
            accents: ["4472C4", "ED7D31", "A5A5A5", "FFC000", "5B9BD5", "70AD47"],
            hlink: "0563C1",
            fol: "954F72",
        },
        Theme::Dark => Palette {
            name: "Pikko Dark",
            dk1: "0B1520",
            lt1: "FFFFFF",
            dk2: "1F3347",
            lt2: "EAF0F5",
            accents: ["FF8A66", "9FD3FF", "FFE2BE", "5B7A99", "E0644A", "6FA8DC"],
            hlink: "9FD3FF",
            fol: "C3B1E1",
        },
    }
}

fn theme_xml(p: &Palette) -> String {
    let [a1, a2, a3, a4, a5, a6] = p.accents;
    let ln = |w: u32| {
        format!(
            "<a:ln w=\"{w}\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>\
<a:prstDash val=\"solid\"/><a:miter lim=\"800000\"/></a:ln>"
        )
    };
    let fill = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    let eff = "<a:effectStyle><a:effectLst/></a:effectStyle>";
    let font = |tag: &str| {
        format!(
            "<a:{tag}><a:latin typeface=\"Calibri\"/><a:ea typeface=\"\"/><a:cs typeface=\"Nirmala UI\"/>\
<a:font script=\"Taml\" typeface=\"Nirmala UI\"/><a:font script=\"Deva\" typeface=\"Nirmala UI\"/></a:{tag}>"
        )
    };
    format!(
        "<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"{n}\"><a:themeElements>\
<a:clrScheme name=\"{n}\">\
<a:dk1><a:srgbClr val=\"{dk1}\"/></a:dk1><a:lt1><a:srgbClr val=\"{lt1}\"/></a:lt1>\
<a:dk2><a:srgbClr val=\"{dk2}\"/></a:dk2><a:lt2><a:srgbClr val=\"{lt2}\"/></a:lt2>\
<a:accent1><a:srgbClr val=\"{a1}\"/></a:accent1><a:accent2><a:srgbClr val=\"{a2}\"/></a:accent2>\
<a:accent3><a:srgbClr val=\"{a3}\"/></a:accent3><a:accent4><a:srgbClr val=\"{a4}\"/></a:accent4>\
<a:accent5><a:srgbClr val=\"{a5}\"/></a:accent5><a:accent6><a:srgbClr val=\"{a6}\"/></a:accent6>\
<a:hlink><a:srgbClr val=\"{hl}\"/></a:hlink><a:folHlink><a:srgbClr val=\"{fol}\"/></a:folHlink></a:clrScheme>\
<a:fontScheme name=\"{n}\">{maj}{min}</a:fontScheme>\
<a:fmtScheme name=\"{n}\"><a:fillStyleLst>{fill}{fill}{fill}</a:fillStyleLst>\
<a:lnStyleLst>{l1}{l2}{l3}</a:lnStyleLst><a:effectStyleLst>{eff}{eff}{eff}</a:effectStyleLst>\
<a:bgFillStyleLst>{fill}{fill}{fill}</a:bgFillStyleLst></a:fmtScheme>\
</a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>",
        n = p.name,
        dk1 = p.dk1,
        lt1 = p.lt1,
        dk2 = p.dk2,
        lt2 = p.lt2,
        hl = p.hlink,
        fol = p.fol,
        maj = font("majorFont"),
        min = font("minorFont"),
        l1 = ln(6350),
        l2 = ln(12700),
        l3 = ln(19050),
    )
}

// ---------- shapes ----------

fn xfrm(r: Rect) -> String {
    format!(
        "<a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>",
        r.0, r.1, r.2, r.3
    )
}

const GROUP_HEAD: &str = "<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
<p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>";

/// A placeholder shape. `ph` is the attribute text of `p:ph`; `inner` is everything inside
/// `p:txBody`.
fn ph_sp(id: u32, name: &str, ph: &str, rect: Option<Rect>, inner: &str) -> String {
    let sp_pr = rect.map(xfrm).unwrap_or_default();
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
<p:nvPr><p:ph {ph}/></p:nvPr></p:nvSpPr><p:spPr>{sp_pr}</p:spPr><p:txBody>{inner}</p:txBody></p:sp>"
    )
}

fn prompt(text: &str) -> String {
    format!("<a:p><a:r><a:t>{}</a:t></a:r></a:p>", esc(text))
}

const AUTOFIT: &str = "<a:bodyPr><a:normAutofit/></a:bodyPr>";

fn no_bullet(algn: &str, sz: u32) -> String {
    format!(
        "<a:lstStyle><a:lvl1pPr marL=\"0\" indent=\"0\" algn=\"{algn}\"><a:buNone/><a:defRPr sz=\"{sz}\"/></a:lvl1pPr></a:lstStyle>"
    )
}

/// The thin coral bar along the foot of every slide (none in the Plain theme).
fn bar(id: u32) -> String {
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Accent bar\"/><p:cNvSpPr/><p:nvPr userDrawn=\"1\"/></p:nvSpPr>\
<p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:solidFill><a:schemeClr val=\"accent1\"/></a:solidFill><a:ln><a:noFill/></a:ln></p:spPr>\
<p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang=\"en-IN\"/></a:p></p:txBody></p:sp>",
        xfrm((0, SLIDE_H - 91_440, SLIDE_W, 91_440))
    )
}

// ---------- master, layouts, notes master ----------

fn lvl_body(n: u32, mar: u32, indent: i32, sz: u32) -> String {
    format!(
        "<a:lvl{n}pPr marL=\"{mar}\" indent=\"{indent}\" algn=\"l\" defTabSz=\"914400\" rtl=\"0\" eaLnBrk=\"1\" latinLnBrk=\"0\" hangingPunct=\"1\">\
<a:lnSpc><a:spcPct val=\"100000\"/></a:lnSpc><a:spcBef><a:spcPts val=\"600\"/></a:spcBef>\
<a:buFont typeface=\"Arial\"/><a:buChar char=\"&#8226;\"/>\
<a:defRPr sz=\"{sz}\" kern=\"1200\"><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill>\
<a:latin typeface=\"+mn-lt\"/><a:ea typeface=\"+mn-ea\"/><a:cs typeface=\"+mn-cs\"/></a:defRPr></a:lvl{n}pPr>"
    )
}

fn master_xml(t: Theme) -> String {
    let clr_map = if t == Theme::Dark {
        "<p:clrMap bg1=\"dk1\" tx1=\"lt1\" bg2=\"dk2\" tx2=\"lt2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/>"
    } else {
        "<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/>"
    };
    let decor = if t == Theme::Plain {
        String::new()
    } else {
        bar(4)
    };
    let title_bp = "<a:bodyPr vert=\"horz\" lIns=\"91440\" tIns=\"45720\" rIns=\"91440\" bIns=\"45720\" rtlCol=\"0\" anchor=\"ctr\"><a:normAutofit/></a:bodyPr>";
    let body_bp = "<a:bodyPr vert=\"horz\" lIns=\"91440\" tIns=\"45720\" rIns=\"91440\" bIns=\"45720\" rtlCol=\"0\"><a:normAutofit/></a:bodyPr>";
    let shapes = format!(
        "{}{}{decor}",
        ph_sp(
            2,
            "Title Placeholder 1",
            "type=\"title\"",
            Some(TITLE_BOX),
            &format!(
                "{title_bp}<a:lstStyle/>{}",
                prompt("Click to edit the title")
            )
        ),
        ph_sp(
            3,
            "Text Placeholder 2",
            "type=\"body\" idx=\"1\"",
            Some(BODY_BOX),
            &format!("{body_bp}<a:lstStyle/>{}", prompt("Click to edit the text"))
        ),
    );
    let ids: String = (1..=5)
        .map(|i| {
            format!(
                "<p:sldLayoutId id=\"{}\" r:id=\"rId{i}\"/>",
                2_147_483_648u64 + i
            )
        })
        .collect();
    let bodies = format!(
        "{}{}{}{}{}",
        lvl_body(1, 342_900, -342_900, 2400),
        lvl_body(2, 742_950, -285_750, 2000),
        lvl_body(3, 1_143_000, -228_600, 1800),
        lvl_body(4, 1_600_200, -228_600, 1600),
        lvl_body(5, 2_057_400, -228_600, 1600),
    );
    format!(
        "<p:sldMaster {NS}><p:cSld><p:bg><p:bgPr><a:solidFill><a:schemeClr val=\"bg1\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>\
<p:spTree>{GROUP_HEAD}{shapes}</p:spTree></p:cSld>{clr_map}<p:sldLayoutIdLst>{ids}</p:sldLayoutIdLst>\
<p:txStyles><p:titleStyle><a:lvl1pPr algn=\"l\" defTabSz=\"914400\" rtl=\"0\" eaLnBrk=\"1\" latinLnBrk=\"0\" hangingPunct=\"1\">\
<a:lnSpc><a:spcPct val=\"90000\"/></a:lnSpc><a:spcBef><a:spcPct val=\"0\"/></a:spcBef><a:buNone/>\
<a:defRPr sz=\"3600\" b=\"1\" kern=\"1200\"><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill>\
<a:latin typeface=\"+mj-lt\"/><a:ea typeface=\"+mj-ea\"/><a:cs typeface=\"+mj-cs\"/></a:defRPr></a:lvl1pPr></p:titleStyle>\
<p:bodyStyle>{bodies}</p:bodyStyle>\
<p:otherStyle><a:defPPr><a:defRPr lang=\"en-IN\"/></a:defPPr>\
<a:lvl1pPr marL=\"0\" algn=\"l\" defTabSz=\"914400\" rtl=\"0\" eaLnBrk=\"1\" latinLnBrk=\"0\" hangingPunct=\"1\">\
<a:defRPr sz=\"1800\" kern=\"1200\"><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill>\
<a:latin typeface=\"+mn-lt\"/><a:ea typeface=\"+mn-ea\"/><a:cs typeface=\"+mn-cs\"/></a:defRPr></a:lvl1pPr></p:otherStyle>\
</p:txStyles></p:sldMaster>"
    )
}

const LAYOUTS: [(Layout, &str, &str); 5] = [
    (Layout::Title, "title", "Title"),
    (Layout::TitleBody, "obj", "Title and Body"),
    (Layout::TwoColumn, "twoObj", "Two Columns"),
    (Layout::Section, "secHead", "Section"),
    (Layout::Picture, "picTx", "Picture"),
];

fn layout_index(l: Layout) -> usize {
    LAYOUTS.iter().position(|(x, _, _)| *x == l).unwrap_or(1) + 1
}

fn layout_xml(l: Layout) -> String {
    let (_, kind, name) = LAYOUTS[layout_index(l) - 1];
    let title = |id: u32, ph: &str, rect: Option<Rect>, bp: &str, lst: &str| {
        ph_sp(
            id,
            "Title 1",
            ph,
            rect,
            &format!("{bp}{lst}{}", prompt("Click to edit the title")),
        )
    };
    let text = |id: u32, ph: &str, rect: Option<Rect>, lst: &str| {
        ph_sp(
            id,
            &format!("Text Placeholder {}", id - 1),
            ph,
            rect,
            &format!("{AUTOFIT}{lst}{}", prompt("Click to edit the text")),
        )
    };
    let shapes = match l {
        Layout::Title => {
            let lst = "<a:lstStyle><a:lvl1pPr algn=\"ctr\"><a:defRPr sz=\"5400\"/></a:lvl1pPr></a:lstStyle>";
            format!(
                "{}{}",
                title(
                    2,
                    "type=\"ctrTitle\"",
                    Some(CTR_TITLE_BOX),
                    "<a:bodyPr anchor=\"b\"><a:normAutofit/></a:bodyPr>",
                    lst
                ),
                text(
                    3,
                    "type=\"subTitle\" idx=\"1\"",
                    Some(SUBTITLE_BOX),
                    &no_bullet("ctr", 2800)
                )
            )
        }
        Layout::TitleBody => format!(
            "{}{}",
            title(2, "type=\"title\"", None, AUTOFIT, "<a:lstStyle/>"),
            text(3, "idx=\"1\"", None, "<a:lstStyle/>")
        ),
        Layout::TwoColumn => format!(
            "{}{}{}",
            title(2, "type=\"title\"", None, AUTOFIT, "<a:lstStyle/>"),
            text(
                3,
                "sz=\"half\" idx=\"1\"",
                Some(LEFT_BOX),
                "<a:lstStyle><a:lvl1pPr><a:defRPr sz=\"2200\"/></a:lvl1pPr></a:lstStyle>"
            ),
            text(
                4,
                "sz=\"half\" idx=\"2\"",
                Some(RIGHT_BOX),
                "<a:lstStyle><a:lvl1pPr><a:defRPr sz=\"2200\"/></a:lvl1pPr></a:lstStyle>"
            )
        ),
        Layout::Section => format!(
            "{}{}",
            title(
                2,
                "type=\"title\"",
                Some(SECTION_TITLE_BOX),
                "<a:bodyPr anchor=\"b\"><a:normAutofit/></a:bodyPr>",
                "<a:lstStyle><a:lvl1pPr><a:defRPr sz=\"4800\"/></a:lvl1pPr></a:lstStyle>"
            ),
            text(
                3,
                "type=\"body\" idx=\"1\"",
                Some(SECTION_BODY_BOX),
                &no_bullet("l", 2400)
            )
        ),
        Layout::Picture => format!(
            "{}{}{}",
            title(2, "type=\"title\"", None, AUTOFIT, "<a:lstStyle/>"),
            ph_sp(
                3,
                "Picture Placeholder 2",
                "type=\"pic\" idx=\"1\"",
                Some(PIC_BOX),
                &format!(
                    "<a:bodyPr/>{}{}",
                    no_bullet("l", 2000),
                    prompt("Click the icon to add a picture")
                )
            ),
            text(
                4,
                "type=\"body\" sz=\"half\" idx=\"2\"",
                Some(CAPTION_BOX),
                &no_bullet("l", 2000)
            )
        ),
    };
    format!(
        "<p:sldLayout {NS} type=\"{kind}\" preserve=\"1\"><p:cSld name=\"{name}\"><p:spTree>{GROUP_HEAD}{shapes}</p:spTree></p:cSld>\
<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"
    )
}

fn notes_master_xml() -> String {
    format!(
        "<p:notesMaster {NS}><p:cSld><p:bg><p:bgRef idx=\"1001\"><a:schemeClr val=\"bg1\"/></p:bgRef></p:bg><p:spTree>{GROUP_HEAD}\
<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image Placeholder 1\"/><p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr>\
<p:nvPr><p:ph type=\"sldImg\" idx=\"2\"/></p:nvPr></p:nvSpPr><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>\
<a:noFill/><a:ln w=\"12700\"><a:solidFill><a:prstClr val=\"black\"/></a:solidFill></a:ln></p:spPr></p:sp>\
{}</p:spTree></p:cSld>\
<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/>\
</p:notesMaster>",
        xfrm((685_800, 1_143_000, 5_486_400, 3_086_100)),
        ph_sp(
            3,
            "Notes Placeholder 2",
            "type=\"body\" sz=\"quarter\" idx=\"3\"",
            Some((685_800, 4_400_550, 5_486_400, 3_600_450)),
            &format!(
                "<a:bodyPr/><a:lstStyle/>{}",
                prompt("Click to edit the notes")
            )
        ),
    )
}

// ---------- slides ----------

struct SlideRel {
    kind: &'static str,
    target: String,
    external: bool,
}

/// Relationships of one slide, ids rId1.. in the order added.
struct SlideCtx {
    rels: Vec<SlideRel>,
    links: BTreeMap<String, String>,
    next_shape: u32,
}

impl SlideCtx {
    fn add_rel(&mut self, kind: &'static str, target: String, external: bool) -> String {
        self.rels.push(SlideRel {
            kind,
            target,
            external,
        });
        format!("rId{}", self.rels.len())
    }

    fn shape_id(&mut self) -> u32 {
        self.next_shape += 1;
        self.next_shape
    }
}

fn rels_xml(rels: &[SlideRel]) -> String {
    let mut s = String::from(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for (i, r) in rels.iter().enumerate() {
        s.push_str(&format!(
            "<Relationship Id=\"rId{}\" Type=\"{REL}/{}\" Target=\"{}\"{}/>",
            i + 1,
            r.kind,
            esc(&r.target),
            if r.external {
                " TargetMode=\"External\""
            } else {
                ""
            }
        ));
    }
    s.push_str("</Relationships>");
    s
}

fn rpr(sc: &mut SlideCtx, run: &Run, lang: Option<&str>) -> String {
    let mut attrs = String::new();
    if let Some(l) = lang {
        attrs.push_str(&format!(" lang=\"{l}\""));
    }
    if let Some(sz) = run.size_pt {
        attrs.push_str(&format!(" sz=\"{}\"", u32::from(sz) * 100));
    }
    if run.bold {
        attrs.push_str(" b=\"1\"");
    }
    if run.italic {
        attrs.push_str(" i=\"1\"");
    }
    if run.underline {
        attrs.push_str(" u=\"sng\"");
    }
    attrs.push_str(" dirty=\"0\"");
    let mut kids = String::new();
    if let Some(c) = run.color {
        kids.push_str(&format!(
            "<a:solidFill><a:srgbClr val=\"{:02X}{:02X}{:02X}\"/></a:solidFill>",
            c.r, c.g, c.b
        ));
    }
    if let Some(f) = run.font {
        kids.push_str(&format!("<a:latin typeface=\"{}\"/>", font_name(f)));
    }
    if lang.is_some() {
        kids.push_str("<a:cs typeface=\"Nirmala UI\"/>");
    }
    if let Some(l) = &run.link {
        let id = match sc.links.get(l) {
            Some(id) => id.clone(),
            None => {
                let id = sc.add_rel("hyperlink", l.clone(), true);
                sc.links.insert(l.clone(), id.clone());
                id
            }
        };
        kids.push_str(&format!("<a:hlinkClick r:id=\"{id}\"/>"));
    }
    if kids.is_empty() {
        format!("<a:rPr{attrs}/>")
    } else {
        format!("<a:rPr{attrs}>{kids}</a:rPr>")
    }
}

/// One paragraph from a list of runs. Line feeds become `a:br`; an empty paragraph is `<a:p/>`.
fn para(sc: &mut SlideCtx, runs: &[Run]) -> String {
    let mut out = String::new();
    for r in runs {
        if r.text.is_empty() {
            continue;
        }
        let lang = complex_lang(&r.text);
        let props = rpr(sc, r, lang);
        let mut first = true;
        for seg in r.text.split('\n') {
            if !first {
                out.push_str(&format!("<a:br>{props}</a:br>"));
            }
            first = false;
            let seg = seg.replace('\r', "");
            if seg.is_empty() {
                continue;
            }
            out.push_str(&format!("<a:r>{props}<a:t>{}</a:t></a:r>", esc(&seg)));
        }
    }
    if out.is_empty() {
        "<a:p/>".into()
    } else {
        format!("<a:p>{out}</a:p>")
    }
}

fn paras(sc: &mut SlideCtx, items: &[Vec<Run>]) -> String {
    items.iter().map(|p| para(sc, p)).collect()
}

fn plain_title(s: &Slide) -> String {
    let t: String = s.title.iter().map(|r| r.text.as_str()).collect::<String>();
    let t = t.replace(['\n', '\r'], " ");
    let t = t.trim();
    if t.is_empty() {
        "Picture".into()
    } else {
        t.chars().take(200).collect()
    }
}

/// Fit a w x h picture inside `r`, centred, keeping its shape.
fn fit(r: Rect, w: u32, h: u32) -> Rect {
    let (w, h) = (i64::from(w).max(1), i64::from(h).max(1));
    // Compare w/h with r.2/r.3 without division.
    let (cx, cy) = if w * r.3 >= h * r.2 {
        (r.2, (r.2 * h / w).max(1))
    } else {
        ((r.3 * w / h).max(1), r.3)
    };
    (r.0 + (r.2 - cx) / 2, r.1 + (r.3 - cy) / 2, cx, cy)
}

struct Media {
    /// asset -> file name in `ppt/media`.
    names: BTreeMap<AssetId, String>,
}

#[allow(clippy::too_many_arguments)]
fn pic_xml(
    sc: &mut SlideCtx,
    media: &mut Media,
    c: &Container,
    asset: &AssetId,
    alt: &str,
    boxr: Rect,
    in_placeholder: bool,
) -> Result<String, ExportError> {
    let bytes = c
        .assets
        .get(asset)
        .ok_or_else(|| ExportError::Backend("a picture is missing".into()))?;
    let (w, h, ext) = image_info(bytes)
        .filter(|(w, h, _)| *w > 0 && *h > 0)
        .ok_or_else(|| ExportError::Backend("a picture has no readable size".into()))?;
    let next = media.names.len() + 1;
    let name = media
        .names
        .entry(asset.clone())
        .or_insert_with(|| format!("image{next}.{ext}"))
        .clone();
    let rid = sc.add_rel("image", format!("../media/{name}"), false);
    let id = sc.shape_id();
    let alt = esc(alt);
    let nv = if in_placeholder {
        "<p:cNvPicPr><a:picLocks noGrp=\"1\" noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr><p:ph type=\"pic\" idx=\"1\"/></p:nvPr>"
    } else {
        "<p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/>"
    };
    Ok(format!(
        "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Picture {id}\" descr=\"{alt}\"/>{nv}</p:nvPicPr>\
<p:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>\
<p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",
        xfrm(fit(boxr, w, h))
    ))
}

/// Returns the slide part and its relationships (layout first, notes second when present).
fn slide_xml(
    c: &Container,
    media: &mut Media,
    s: &Slide,
    n: usize,
    has_notes: bool,
) -> Result<(String, String), ExportError> {
    let mut sc = SlideCtx {
        rels: Vec::new(),
        links: BTreeMap::new(),
        next_shape: 1,
    };
    sc.add_rel(
        "slideLayout",
        format!("../slideLayouts/slideLayout{}.xml", layout_index(s.layout)),
        false,
    );
    if has_notes {
        sc.add_rel(
            "notesSlide",
            format!("../notesSlides/notesSlide{n}.xml"),
            false,
        );
    }

    let mut shapes = String::new();
    let title_ph = if s.layout == Layout::Title {
        "type=\"ctrTitle\""
    } else {
        "type=\"title\""
    };
    let id = sc.shape_id();
    let title_body = format!("<a:bodyPr/><a:lstStyle/>{}", para(&mut sc, &s.title));
    shapes.push_str(&ph_sp(id, "Title", title_ph, None, &title_body));

    let text_ph = |sc: &mut SlideCtx, ph: &str, items: &[Vec<Run>]| -> String {
        if items.is_empty() {
            return String::new();
        }
        let id = sc.shape_id();
        let inner = format!("{AUTOFIT}<a:lstStyle/>{}", paras(sc, items));
        ph_sp(id, "Text", ph, None, &inner)
    };
    let mut picture = |sc: &mut SlideCtx, in_ph: bool| -> Result<String, ExportError> {
        match &s.image {
            Some(a) => {
                let boxr = if in_ph { PIC_BOX } else { FREE_PIC_BOX };
                pic_xml(sc, media, c, a, &plain_title(s), boxr, in_ph)
            }
            None => Ok(String::new()),
        }
    };
    match s.layout {
        Layout::Title => shapes.push_str(&text_ph(&mut sc, "type=\"subTitle\" idx=\"1\"", &s.body)),
        Layout::TitleBody => {
            shapes.push_str(&text_ph(&mut sc, "idx=\"1\"", &s.body));
            shapes.push_str(&picture(&mut sc, false)?);
        }
        Layout::TwoColumn => {
            shapes.push_str(&text_ph(&mut sc, "sz=\"half\" idx=\"1\"", &s.body));
            shapes.push_str(&text_ph(&mut sc, "sz=\"half\" idx=\"2\"", &s.right));
            shapes.push_str(&picture(&mut sc, false)?);
        }
        Layout::Section => {
            shapes.push_str(&text_ph(&mut sc, "type=\"body\" idx=\"1\"", &s.body));
            shapes.push_str(&picture(&mut sc, false)?);
        }
        Layout::Picture => {
            shapes.push_str(&picture(&mut sc, true)?);
            shapes.push_str(&text_ph(
                &mut sc,
                "type=\"body\" sz=\"half\" idx=\"2\"",
                &s.body,
            ));
        }
    }
    // Text in the right-hand column of a layout that has none must not be lost.
    if s.layout != Layout::TwoColumn && !s.right.is_empty() {
        let id = sc.shape_id();
        let inner = format!("{AUTOFIT}<a:lstStyle/>{}", paras(&mut sc, &s.right));
        shapes.push_str(&format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Text {id}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr>\
<p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr><p:txBody>{inner}</p:txBody></p:sp>",
            xfrm(RIGHT_BOX)
        ));
    }

    let xml = format!(
        "<p:sld {NS}><p:cSld><p:spTree>{GROUP_HEAD}{shapes}</p:spTree></p:cSld>\
<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"
    );
    Ok((xml, rels_xml(&sc.rels)))
}

fn notes_slide_xml(notes: &str) -> String {
    let mut sc = SlideCtx {
        rels: Vec::new(),
        links: BTreeMap::new(),
        next_shape: 1,
    };
    let lines: Vec<Vec<Run>> = notes
        .replace('\r', "")
        .split('\n')
        .map(|l| vec![Run::plain(l)])
        .collect();
    let body = paras(&mut sc, &lines);
    format!(
        "<p:notes {NS}><p:cSld><p:spTree>{GROUP_HEAD}\
<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image Placeholder 1\"/><p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr>\
<p:nvPr><p:ph type=\"sldImg\"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp>\
{}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>",
        ph_sp(
            3,
            "Notes Placeholder 2",
            "type=\"body\" idx=\"1\"",
            None,
            &format!("<a:bodyPr/><a:lstStyle/>{body}")
        )
    )
}

// ---------- package ----------

pub(crate) fn pptx(c: &Container) -> Result<Vec<u8>, ExportError> {
    let Body::Deck(d) = &c.body else {
        return Err(ExportError::Unsupported(
            "Only presentations can be saved as PowerPoint files.".into(),
        ));
    };
    let mut media = Media {
        names: BTreeMap::new(),
    };
    let mut slides: Vec<(String, String)> = Vec::new();
    let mut notes: Vec<Option<String>> = Vec::new();
    for (i, s) in d.slides.iter().enumerate() {
        let has_notes = !s.notes.trim().is_empty();
        slides.push(slide_xml(c, &mut media, s, i + 1, has_notes)?);
        notes.push(has_notes.then(|| notes_slide_xml(&s.notes)));
    }

    let pal = palette(d.theme);
    let plain = palette(Theme::Plain);

    // presentation.xml and its relationships. Fixed ids first: master, notes master, theme,
    // presProps, viewProps, tableStyles; then one per slide.
    let mut pres_rels = format!(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"{REL}/slideMaster\" Target=\"slideMasters/slideMaster1.xml\"/>\
<Relationship Id=\"rId2\" Type=\"{REL}/notesMaster\" Target=\"notesMasters/notesMaster1.xml\"/>\
<Relationship Id=\"rId3\" Type=\"{REL}/theme\" Target=\"theme/theme1.xml\"/>\
<Relationship Id=\"rId4\" Type=\"{REL}/presProps\" Target=\"presProps.xml\"/>\
<Relationship Id=\"rId5\" Type=\"{REL}/viewProps\" Target=\"viewProps.xml\"/>\
<Relationship Id=\"rId6\" Type=\"{REL}/tableStyles\" Target=\"tableStyles.xml\"/>"
    );
    let mut sld_ids = String::new();
    for i in 0..slides.len() {
        pres_rels.push_str(&format!(
            "<Relationship Id=\"rId{}\" Type=\"{REL}/slide\" Target=\"slides/slide{}.xml\"/>",
            7 + i,
            i + 1
        ));
        sld_ids.push_str(&format!(
            "<p:sldId id=\"{}\" r:id=\"rId{}\"/>",
            256 + i,
            7 + i
        ));
    }
    pres_rels.push_str("</Relationships>");
    let sld_list = if sld_ids.is_empty() {
        String::new()
    } else {
        format!("<p:sldIdLst>{sld_ids}</p:sldIdLst>")
    };
    let presentation = format!(
        "<p:presentation {NS} saveSubsetFonts=\"1\">\
<p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>\
<p:notesMasterIdLst><p:notesMasterId r:id=\"rId2\"/></p:notesMasterIdLst>\
{sld_list}<p:sldSz cx=\"{SLIDE_W}\" cy=\"{SLIDE_H}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>"
    );

    let mut content_types = format!(
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Default Extension=\"png\" ContentType=\"image/png\"/>\
<Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>\
<Override PartName=\"/ppt/presentation.xml\" ContentType=\"{CT}.presentationml.presentation.main+xml\"/>\
<Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"{CT}.presentationml.slideMaster+xml\"/>\
<Override PartName=\"/ppt/notesMasters/notesMaster1.xml\" ContentType=\"{CT}.presentationml.notesMaster+xml\"/>\
<Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"{CT}.theme+xml\"/>\
<Override PartName=\"/ppt/theme/theme2.xml\" ContentType=\"{CT}.theme+xml\"/>\
<Override PartName=\"/ppt/presProps.xml\" ContentType=\"{CT}.presentationml.presProps+xml\"/>\
<Override PartName=\"/ppt/viewProps.xml\" ContentType=\"{CT}.presentationml.viewProps+xml\"/>\
<Override PartName=\"/ppt/tableStyles.xml\" ContentType=\"{CT}.presentationml.tableStyles+xml\"/>{CT_CORE}"
    );
    for i in 1..=LAYOUTS.len() {
        content_types.push_str(&format!(
            "<Override PartName=\"/ppt/slideLayouts/slideLayout{i}.xml\" ContentType=\"{CT}.presentationml.slideLayout+xml\"/>"
        ));
    }
    for i in 0..slides.len() {
        content_types.push_str(&format!(
            "<Override PartName=\"/ppt/slides/slide{}.xml\" ContentType=\"{CT}.presentationml.slide+xml\"/>",
            i + 1
        ));
        if notes[i].is_some() {
            content_types.push_str(&format!(
                "<Override PartName=\"/ppt/notesSlides/notesSlide{}.xml\" ContentType=\"{CT}.presentationml.notesSlide+xml\"/>",
                i + 1
            ));
        }
    }
    content_types.push_str("</Types>");

    let mut pkg = Package::new();
    pkg.add_xml("[Content_Types].xml", &content_types)?;
    pkg.add_xml("_rels/.rels", &root_rels("ppt/presentation.xml"))?;
    pkg.add_xml("docProps/core.xml", &core_props(&d.title))?;
    pkg.add_xml("ppt/presentation.xml", &presentation)?;
    pkg.add_xml("ppt/_rels/presentation.xml.rels", &pres_rels)?;
    pkg.add_xml("ppt/presProps.xml", &format!("<p:presentationPr {NS}/>"))?;
    pkg.add_xml("ppt/viewProps.xml", &format!("<p:viewPr {NS}/>"))?;
    pkg.add_xml(
        "ppt/tableStyles.xml",
        "<a:tblStyleLst xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" def=\"{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}\"/>",
    )?;
    pkg.add_xml("ppt/theme/theme1.xml", &theme_xml(&pal))?;
    pkg.add_xml("ppt/theme/theme2.xml", &theme_xml(&plain))?;

    // Master, with its five layouts and the theme.
    let mut master_rels = String::from(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for i in 1..=LAYOUTS.len() {
        master_rels.push_str(&format!(
            "<Relationship Id=\"rId{i}\" Type=\"{REL}/slideLayout\" Target=\"../slideLayouts/slideLayout{i}.xml\"/>"
        ));
    }
    master_rels.push_str(&format!(
        "<Relationship Id=\"rId{}\" Type=\"{REL}/theme\" Target=\"../theme/theme1.xml\"/></Relationships>",
        LAYOUTS.len() + 1
    ));
    pkg.add_xml("ppt/slideMasters/slideMaster1.xml", &master_xml(d.theme))?;
    pkg.add_xml("ppt/slideMasters/_rels/slideMaster1.xml.rels", &master_rels)?;
    let layout_rels = format!(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"{REL}/slideMaster\" Target=\"../slideMasters/slideMaster1.xml\"/></Relationships>"
    );
    for (i, (l, _, _)) in LAYOUTS.iter().enumerate() {
        pkg.add_xml(
            &format!("ppt/slideLayouts/slideLayout{}.xml", i + 1),
            &layout_xml(*l),
        )?;
        pkg.add_xml(
            &format!("ppt/slideLayouts/_rels/slideLayout{}.xml.rels", i + 1),
            &layout_rels,
        )?;
    }

    pkg.add_xml("ppt/notesMasters/notesMaster1.xml", &notes_master_xml())?;
    pkg.add_xml(
        "ppt/notesMasters/_rels/notesMaster1.xml.rels",
        &format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"{REL}/theme\" Target=\"../theme/theme2.xml\"/></Relationships>"
        ),
    )?;

    for (i, (xml, rels)) in slides.iter().enumerate() {
        let n = i + 1;
        pkg.add_xml(&format!("ppt/slides/slide{n}.xml"), xml)?;
        pkg.add_xml(&format!("ppt/slides/_rels/slide{n}.xml.rels"), rels)?;
        if let Some(nx) = &notes[i] {
            pkg.add_xml(&format!("ppt/notesSlides/notesSlide{n}.xml"), nx)?;
            pkg.add_xml(
                &format!("ppt/notesSlides/_rels/notesSlide{n}.xml.rels"),
                &format!(
                    "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"{REL}/notesMaster\" Target=\"../notesMasters/notesMaster1.xml\"/>\
<Relationship Id=\"rId2\" Type=\"{REL}/slide\" Target=\"../slides/slide{n}.xml\"/></Relationships>"
                ),
            )?;
        }
    }

    let mut files: Vec<(&String, &AssetId)> = media.names.iter().map(|(a, n)| (n, a)).collect();
    files.sort();
    for (name, asset) in files {
        pkg.add(&format!("ppt/media/{name}"), &c.assets[asset])?;
    }
    pkg.finish()
}
