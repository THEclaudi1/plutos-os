//! Word export. Mapping: headings use styles Heading1-3, lists use real numbering parts, table
//! header rows carry `w:tblHeader`, pictures embed with alt text, runs with Tamil or Devanagari
//! text carry complex-script markup.

use crate::{CT_CORE, ExportError, Package, core_props, esc, root_rels};
use pikko_doc::{Align, AssetId, Block, Container, Document, Font, Page, Run};
use std::collections::BTreeMap;

const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"";

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const EMU_PER_DXA: u64 = 635;
const MARGIN_DXA: u32 = 1440;

/// Page size in twentieths of a point: (width, height).
fn page_dxa(p: Page) -> (u32, u32) {
    match p {
        Page::A4 => (11906, 16838),
        Page::Letter => (12240, 15840),
    }
}

pub(crate) fn font_name(f: Font) -> &'static str {
    match f {
        Font::Calibri => "Calibri",
        Font::Cambria => "Cambria",
        Font::Arial => "Arial",
        Font::TimesNewRoman => "Times New Roman",
        Font::CourierNew => "Courier New",
    }
}

/// The language tag for complex-script text: Tamil first, then Devanagari.
pub(crate) fn complex_lang(text: &str) -> Option<&'static str> {
    let mut found = None;
    for ch in text.chars() {
        match ch as u32 {
            0x0B80..=0x0BFF => return Some("ta-IN"),
            0x0900..=0x097F => found = found.or(Some("hi-IN")),
            _ => {}
        }
    }
    found
}

struct Rel {
    id: String,
    kind: &'static str,
    target: String,
    external: bool,
}

struct Ctx {
    rels: Vec<Rel>,
    links: BTreeMap<String, String>,
    media: BTreeMap<AssetId, (String, String)>,
    /// One entry per list, in order: true when numbered. List k uses numId k+1.
    lists: Vec<bool>,
    next_docpr: u32,
    text_width_dxa: u32,
}

impl Ctx {
    fn add_rel(&mut self, kind: &'static str, target: String, external: bool) -> String {
        let id = format!("rId{}", self.rels.len() + 1);
        self.rels.push(Rel {
            id: id.clone(),
            kind,
            target,
            external,
        });
        id
    }
}

/// Run properties, in the order the schema wants them. `base_pt` is the size a run without its
/// own size gets (its style's size), needed so a complex-script size can equal it.
fn rpr(run: &Run, base_pt: u8, lang: Option<&str>, force_bold: bool) -> String {
    let mut s = String::new();
    if run.link.is_some() {
        s.push_str("<w:rStyle w:val=\"Hyperlink\"/>");
    }
    let font = run.font.map(font_name);
    match (font, lang) {
        (Some(f), Some(_)) => s.push_str(&format!(
            "<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" w:cs=\"Nirmala UI\"/>"
        )),
        (Some(f), None) => s.push_str(&format!("<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\"/>")),
        (None, Some(_)) => s.push_str("<w:rFonts w:cs=\"Nirmala UI\"/>"),
        (None, None) => {}
    }
    if run.bold || force_bold {
        s.push_str(if lang.is_some() {
            "<w:b/><w:bCs/>"
        } else {
            "<w:b/>"
        });
    }
    if run.italic {
        s.push_str(if lang.is_some() {
            "<w:i/><w:iCs/>"
        } else {
            "<w:i/>"
        });
    }
    if let Some(c) = run.color {
        s.push_str(&format!(
            "<w:color w:val=\"{:02X}{:02X}{:02X}\"/>",
            c.r, c.g, c.b
        ));
    }
    if lang.is_some() || run.size_pt.is_some() {
        let half = u32::from(run.size_pt.unwrap_or(base_pt)) * 2;
        s.push_str(&format!(
            "<w:sz w:val=\"{half}\"/><w:szCs w:val=\"{half}\"/>"
        ));
    }
    if run.underline {
        s.push_str("<w:u w:val=\"single\"/>");
    }
    if let Some(l) = lang {
        s.push_str(&format!("<w:cs/><w:lang w:bidi=\"{l}\"/>"));
    }
    if s.is_empty() {
        s
    } else {
        format!("<w:rPr>{s}</w:rPr>")
    }
}

/// The text of a run as `w:t`, `w:tab` and `w:br` children.
fn run_content(text: &str) -> String {
    let mut out = String::new();
    let mut seg = String::new();
    let flush = |seg: &mut String, out: &mut String| {
        if !seg.is_empty() {
            out.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t>", esc(seg)));
            seg.clear();
        }
    };
    for ch in text.chars() {
        match ch {
            '\n' => {
                flush(&mut seg, &mut out);
                out.push_str("<w:br/>");
            }
            '\r' => {}
            '\t' => {
                flush(&mut seg, &mut out);
                out.push_str("<w:tab/>");
            }
            c => seg.push(c),
        }
    }
    flush(&mut seg, &mut out);
    out
}

fn runs_xml(ctx: &mut Ctx, runs: &[Run], base_pt: u8, bold: bool) -> String {
    let mut out = String::new();
    for r in runs {
        let content = run_content(&r.text);
        if content.is_empty() {
            continue;
        }
        let lang = complex_lang(&r.text);
        let run = format!("<w:r>{}{content}</w:r>", rpr(r, base_pt, lang, bold));
        match &r.link {
            Some(l) => {
                let id = match ctx.links.get(l) {
                    Some(id) => id.clone(),
                    None => {
                        let id = ctx.add_rel("hyperlink", l.clone(), true);
                        ctx.links.insert(l.clone(), id.clone());
                        id
                    }
                };
                out.push_str(&format!("<w:hyperlink r:id=\"{id}\">{run}</w:hyperlink>"));
            }
            None => out.push_str(&run),
        }
    }
    out
}

fn jc(a: Align) -> &'static str {
    match a {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
        Align::Justify => "both",
    }
}

/// (width, height, extension) of a PNG or JPEG. The validator has already accepted the bytes.
pub(crate) fn image_info(bytes: &[u8]) -> Option<(u32, u32, &'static str)> {
    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.starts_with(PNG) && bytes.len() >= 24 {
        let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        return Some((w, h, "png"));
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        let mut i = 2;
        while i + 4 <= bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            let m = bytes[i + 1];
            if m == 0xFF {
                i += 1;
                continue;
            }
            if m == 0xD8 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
                i += 2;
                continue;
            }
            let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
            if matches!(m, 0xC0..=0xCF) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
                if i + 9 > bytes.len() {
                    return None;
                }
                let h = u32::from(u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]));
                let w = u32::from(u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]));
                return Some((w, h, "jpeg"));
            }
            i += 2 + len;
        }
    }
    None
}

fn image_xml(
    ctx: &mut Ctx,
    c: &Container,
    asset: &AssetId,
    alt: &str,
    width_pct: u8,
) -> Result<String, ExportError> {
    let bytes = c
        .assets
        .get(asset)
        .ok_or_else(|| ExportError::Backend("a picture is missing".into()))?;
    let (w, h, ext) = image_info(bytes)
        .filter(|(w, h, _)| *w > 0 && *h > 0)
        .ok_or_else(|| ExportError::Backend("a picture has no readable size".into()))?;
    if !ctx.media.contains_key(asset) {
        let name = format!("image{}.{ext}", ctx.media.len() + 1);
        let id = ctx.add_rel("image", format!("media/{name}"), false);
        ctx.media.insert(asset.clone(), (id, name));
    }
    let (rid, name) = ctx.media[asset].clone();
    let cx = u64::from(ctx.text_width_dxa) * EMU_PER_DXA * u64::from(width_pct) / 100;
    let cy = (cx * u64::from(h) / u64::from(w)).max(1);
    ctx.next_docpr += 1;
    let n = ctx.next_docpr;
    let alt = esc(alt);
    Ok(format!(
        "<w:p><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
<wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{n}\" name=\"Picture {n}\" descr=\"{alt}\"/>\
<wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect=\"1\"/></wp:cNvGraphicFramePr>\
<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
<pic:pic><pic:nvPicPr><pic:cNvPr id=\"{n}\" name=\"{name}\" descr=\"{alt}\"/><pic:cNvPicPr/></pic:nvPicPr>\
<pic:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
<pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>\
</a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
    ))
}

fn table_xml(ctx: &mut Ctx, header_rows: u8, rows: &[Vec<Vec<Run>>]) -> String {
    let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0).max(1);
    let col_w = ctx.text_width_dxa / cols as u32;
    let mut s = String::from(
        "<w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/><w:tblW w:w=\"5000\" w:type=\"pct\"/>\
<w:tblLook w:val=\"04A0\"/></w:tblPr><w:tblGrid>",
    );
    for _ in 0..cols {
        s.push_str(&format!("<w:gridCol w:w=\"{col_w}\"/>"));
    }
    s.push_str("</w:tblGrid>");
    for (ri, row) in rows.iter().enumerate() {
        s.push_str("<w:tr>");
        if ri < header_rows as usize {
            s.push_str("<w:trPr><w:tblHeader/></w:trPr>");
        }
        for ci in 0..cols {
            let runs: &[Run] = row.get(ci).map(|v| v.as_slice()).unwrap_or(&[]);
            // Header cells read as headers even where a viewer ignores the header flag.
            let body = runs_xml(ctx, runs, 11, ri < header_rows as usize);
            s.push_str(&format!(
                "<w:tc><w:tcPr><w:tcW w:w=\"{col_w}\" w:type=\"dxa\"/></w:tcPr><w:p>{body}</w:p></w:tc>"
            ));
        }
        s.push_str("</w:tr>");
    }
    // A table must not be the last thing before the next block or the section.
    s.push_str("</w:tbl><w:p/>");
    s
}

pub(crate) fn write(c: &Container, d: &Document) -> Result<Vec<u8>, ExportError> {
    let (pw, ph) = page_dxa(d.page);
    let mut ctx = Ctx {
        rels: Vec::new(),
        links: BTreeMap::new(),
        media: BTreeMap::new(),
        lists: Vec::new(),
        next_docpr: 0,
        text_width_dxa: pw - 2 * MARGIN_DXA,
    };
    // Fixed relationships first so their ids never move.
    ctx.add_rel("styles", "styles.xml".into(), false);
    ctx.add_rel("numbering", "numbering.xml".into(), false);
    ctx.add_rel("settings", "settings.xml".into(), false);

    let mut body = String::new();
    for b in &d.blocks {
        match b {
            Block::Heading { level, runs } => {
                let lvl = (*level).clamp(1, 3);
                let base = match lvl {
                    1 => 20,
                    2 => 16,
                    _ => 14,
                };
                body.push_str(&format!(
                    "<w:p><w:pPr><w:pStyle w:val=\"Heading{lvl}\"/></w:pPr>{}</w:p>",
                    runs_xml(&mut ctx, runs, base, false)
                ));
            }
            Block::Paragraph { align, runs } => {
                body.push_str(&format!(
                    "<w:p><w:pPr><w:jc w:val=\"{}\"/></w:pPr>{}</w:p>",
                    jc(*align),
                    runs_xml(&mut ctx, runs, 11, false)
                ));
            }
            Block::List { ordered, items } => {
                ctx.lists.push(*ordered);
                let num_id = ctx.lists.len();
                for item in items {
                    body.push_str(&format!(
                        "<w:p><w:pPr><w:pStyle w:val=\"ListParagraph\"/><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"{num_id}\"/></w:numPr></w:pPr>{}</w:p>",
                        runs_xml(&mut ctx, item, 11, false)
                    ));
                }
            }
            Block::Table { header_rows, rows } => {
                body.push_str(&table_xml(&mut ctx, *header_rows, rows));
            }
            Block::Image {
                asset,
                alt,
                width_pct,
            } => body.push_str(&image_xml(&mut ctx, c, asset, alt, *width_pct)?),
            Block::PageBreak => body.push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>"),
        }
    }
    let document = format!(
        "<w:document {NS}><w:body>{body}<w:sectPr><w:pgSz w:w=\"{pw}\" w:h=\"{ph}\"/>\
<w:pgMar w:top=\"{MARGIN_DXA}\" w:right=\"{MARGIN_DXA}\" w:bottom=\"{MARGIN_DXA}\" w:left=\"{MARGIN_DXA}\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/>\
</w:sectPr></w:body></w:document>"
    );

    let mut rels = String::from(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for r in &ctx.rels {
        rels.push_str(&format!(
            "<Relationship Id=\"{}\" Type=\"{REL}/{}\" Target=\"{}\"{}/>",
            r.id,
            r.kind,
            esc(&r.target),
            if r.external {
                " TargetMode=\"External\""
            } else {
                ""
            }
        ));
    }
    rels.push_str("</Relationships>");

    let content_types = format!(
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Default Extension=\"png\" ContentType=\"image/png\"/>\
<Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
<Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>\
<Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/>\
{CT_CORE}</Types>"
    );

    let mut pkg = Package::new();
    pkg.add_xml("[Content_Types].xml", &content_types)?;
    pkg.add_xml("_rels/.rels", &root_rels("word/document.xml"))?;
    pkg.add_xml("docProps/core.xml", &core_props(&d.title))?;
    pkg.add_xml("word/document.xml", &document)?;
    pkg.add_xml("word/_rels/document.xml.rels", &rels)?;
    pkg.add_xml("word/styles.xml", &styles_xml())?;
    pkg.add_xml("word/numbering.xml", &numbering_xml(&ctx.lists))?;
    pkg.add_xml("word/settings.xml", SETTINGS)?;
    // Media in the order they were first used (BTreeMap by asset id is stable too, but name order reads better).
    let mut media: Vec<(&String, &AssetId)> = ctx.media.iter().map(|(a, (_, n))| (n, a)).collect();
    media.sort();
    for (name, asset) in media {
        pkg.add(&format!("word/media/{name}"), &c.assets[asset])?;
    }
    pkg.finish()
}

const SETTINGS: &str = "<w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:compat><w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat></w:settings>";

fn heading_style(n: u8, pt: u32, before: u32) -> String {
    let half = pt * 2;
    format!(
        "<w:style w:type=\"paragraph\" w:styleId=\"Heading{n}\"><w:name w:val=\"heading {n}\"/>\
<w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:uiPriority w:val=\"9\"/><w:qFormat/>\
<w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"{before}\" w:after=\"80\"/><w:outlineLvl w:val=\"{}\"/></w:pPr>\
<w:rPr><w:b/><w:bCs/><w:sz w:val=\"{half}\"/><w:szCs w:val=\"{half}\"/></w:rPr></w:style>",
        n - 1
    )
}

fn styles_xml() -> String {
    format!(
        "<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\"/>\
<w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/><w:lang w:val=\"en-IN\"/></w:rPr></w:rPrDefault>\
<w:pPrDefault><w:pPr><w:spacing w:after=\"160\" w:line=\"259\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>\
<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>\
<w:style w:type=\"character\" w:default=\"1\" w:styleId=\"DefaultParagraphFont\"><w:name w:val=\"Default Paragraph Font\"/><w:uiPriority w:val=\"1\"/><w:semiHidden/><w:unhideWhenUsed/></w:style>\
<w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TableNormal\"><w:name w:val=\"Normal Table\"/><w:uiPriority w:val=\"99\"/><w:semiHidden/><w:unhideWhenUsed/>\
<w:tblPr><w:tblInd w:w=\"0\" w:type=\"dxa\"/><w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"108\" w:type=\"dxa\"/><w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"108\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr></w:style>\
{}{}{}\
<w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\"><w:name w:val=\"List Paragraph\"/><w:basedOn w:val=\"Normal\"/><w:uiPriority w:val=\"34\"/><w:qFormat/>\
<w:pPr><w:spacing w:after=\"60\"/><w:ind w:left=\"720\"/><w:contextualSpacing/></w:pPr></w:style>\
<w:style w:type=\"character\" w:styleId=\"Hyperlink\"><w:name w:val=\"Hyperlink\"/><w:basedOn w:val=\"DefaultParagraphFont\"/><w:uiPriority w:val=\"99\"/><w:unhideWhenUsed/>\
<w:rPr><w:color w:val=\"0563C1\"/><w:u w:val=\"single\"/></w:rPr></w:style>\
<w:style w:type=\"table\" w:styleId=\"TableGrid\"><w:name w:val=\"Table Grid\"/><w:basedOn w:val=\"TableNormal\"/><w:uiPriority w:val=\"39\"/>\
<w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr>\
<w:tblPr><w:tblBorders>\
<w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>\
<w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>\
<w:insideH w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:insideV w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>\
</w:tblBorders></w:tblPr></w:style>\
</w:styles>",
        heading_style(1, 20, 360),
        heading_style(2, 16, 240),
        heading_style(3, 14, 200),
    )
}

/// Two abstract definitions (bullets, numbers), one `w:num` per list so numbered lists restart.
fn numbering_xml(lists: &[bool]) -> String {
    let mut s = String::from(
        "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"hybridMultilevel\"/>\
<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{2022}\"/><w:lvlJc w:val=\"left\"/>\
<w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl></w:abstractNum>\
<w:abstractNum w:abstractNumId=\"1\"><w:multiLevelType w:val=\"hybridMultilevel\"/>\
<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/><w:lvlJc w:val=\"left\"/>\
<w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl></w:abstractNum>",
    );
    for (i, ordered) in lists.iter().enumerate() {
        let abs = if *ordered { 1 } else { 0 };
        s.push_str(&format!(
            "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"{abs}\"/>",
            i + 1
        ));
        if *ordered {
            s.push_str(
                "<w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/></w:lvlOverride>",
            );
        }
        s.push_str("</w:num>");
    }
    s.push_str("</w:numbering>");
    s
}
