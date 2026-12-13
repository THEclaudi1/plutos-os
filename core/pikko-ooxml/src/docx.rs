//! Word files. The body (`word/document.xml`) is read into a tree that keeps everything, edited
//! in place, and written back; every other part is carried through untouched unless an edit
//! needs it (styles for a heading style, numbering for a list, relationships for a link).

use crate::dom::{Elem, Node, Xml, escape_text, local, prefix, unescape};
use crate::ops::{
    DocChange, DocOp, Part, RunFormat, check_new_block, diff_blocks, locate, normalize_block,
    normalize_runs, op_err, runs_text,
};
use crate::package::{Package, add_override, kind_is, main_part, parse_rels, rels_name, resolve};
use crate::{OoxmlError, ReadOnlyReason};
use pikko_doc::{
    Align, AssetId, Block, Body, Container, Document, FORMAT_VERSION, Font, Kind, MAX_ASSET_BYTES,
    MAX_BLOCKS, Page, Rgb, Run,
};
use std::collections::{BTreeMap, HashMap};

const MAX_XML_BYTES: usize = 16 * 1024 * 1024;

const NS_W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL_NUMBERING: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering";
const REL_HYPERLINK: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";
const REL_STYLES: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";
const CT_STYLES: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml";
const CT_NUMBERING: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml";

const RPR_ORDER: &[&str] = &[
    "rStyle",
    "rFonts",
    "b",
    "bCs",
    "i",
    "iCs",
    "caps",
    "smallCaps",
    "strike",
    "dstrike",
    "outline",
    "shadow",
    "emboss",
    "imprint",
    "noProof",
    "snapToGrid",
    "vanish",
    "webHidden",
    "color",
    "spacing",
    "w",
    "kern",
    "position",
    "sz",
    "szCs",
    "highlight",
    "u",
    "effect",
    "bdr",
    "shd",
    "fitText",
    "vertAlign",
    "rtl",
    "cs",
    "em",
    "lang",
    "eastAsianLayout",
    "specVanish",
    "oMath",
];
const PPR_ORDER: &[&str] = &[
    "pStyle",
    "keepNext",
    "keepLines",
    "pageBreakBefore",
    "framePr",
    "widowControl",
    "numPr",
    "suppressLineNumbers",
    "pBdr",
    "shd",
    "tabs",
    "suppressAutoHyphens",
    "kinsoku",
    "wordWrap",
    "overflowPunct",
    "topLinePunct",
    "autoSpaceDE",
    "autoSpaceDN",
    "bidi",
    "adjustRightInd",
    "snapToGrid",
    "spacing",
    "ind",
    "contextualSpacing",
    "mirrorIndents",
    "suppressOverlap",
    "jc",
    "textDirection",
    "textAlignment",
    "textboxTightWrap",
    "outlineLvl",
    "divId",
    "cnfStyle",
    "rPr",
    "sectPr",
    "pPrChange",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub author: String,
    pub text: String,
}

/// What is in the file that the Plutos document does not hold. Read only.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DocxInfo {
    pub headers: Vec<String>,
    pub footers: Vec<String>,
    pub comments: Vec<Comment>,
    pub read_only: Option<ReadOnlyReason>,
}

#[derive(Clone)]
struct State {
    doc: Xml,
    doc_dirty: bool,
    rels: Xml,
    rels_dirty: bool,
    styles: Option<Xml>,
    styles_dirty: bool,
    styles_new: bool,
    numbering: Option<Xml>,
    numbering_dirty: bool,
    numbering_new: bool,
}

pub struct DocxFile {
    pkg: Package,
    main: String,
    st: State,
    read_only: Option<ReadOnlyReason>,
    media: HashMap<String, Option<(AssetId, Vec<u8>)>>,
}

// ------------------------------------------------------------------ helpers

fn truthy(e: &Elem) -> bool {
    !matches!(
        e.attr("val").as_deref(),
        Some("0") | Some("false") | Some("off")
    )
}

fn insert_ordered(parent: &mut Elem, e: Elem, order: &[&str]) {
    let rank = |n: &str| order.iter().position(|o| *o == n).unwrap_or(usize::MAX);
    let mine = rank(e.local());
    let at = parent
        .children
        .iter()
        .position(|n| matches!(n, Node::Elem(c) if rank(c.local()) > mine))
        .unwrap_or(parent.children.len());
    parent.children.insert(at, Node::Elem(e));
}

fn path_mut<'a>(mut e: &'a mut Elem, path: &[usize]) -> Option<&'a mut Elem> {
    for i in path {
        match e.children.get_mut(*i) {
            Some(Node::Elem(c)) => e = c,
            _ => return None,
        }
    }
    Some(e)
}

fn path_ref<'a>(mut e: &'a Elem, path: &[usize]) -> Option<&'a Elem> {
    for i in path {
        match e.children.get(*i) {
            Some(Node::Elem(c)) => e = c,
            _ => return None,
        }
    }
    Some(e)
}

/// How many characters a piece of run content holds, and the text itself.
fn atom_text(a: &Elem) -> Option<String> {
    match a.local() {
        "t" => Some(a.deep_text()),
        "tab" => Some("\t".into()),
        "br" => match a.attr("type").as_deref() {
            Some("page") | Some("column") => None,
            _ => Some("\n".into()),
        },
        "cr" => Some("\n".into()),
        "noBreakHyphen" => Some("-".into()),
        _ => None,
    }
}

fn atom_len(a: &Elem) -> usize {
    atom_text(a).map_or(0, |t| t.chars().count())
}

fn run_text(r: &Elem) -> String {
    r.elems().filter_map(atom_text).collect()
}

fn run_len(r: &Elem) -> usize {
    r.elems().map(atom_len).sum()
}

const CONTAINERS: &[&str] = &[
    "hyperlink",
    "ins",
    "smartTag",
    "fldSimple",
    "sdt",
    "sdtContent",
    "customXml",
    "moveTo",
    "dir",
    "bdo",
];

#[derive(Debug, Clone)]
struct RunLoc {
    path: Vec<usize>,
    pos: usize,
    len: usize,
}

fn walk_runs(p: &Elem) -> Vec<RunLoc> {
    fn go(e: &Elem, path: &mut Vec<usize>, pos: &mut usize, out: &mut Vec<RunLoc>) {
        for (i, n) in e.children.iter().enumerate() {
            let Node::Elem(c) = n else { continue };
            if c.is("r") {
                let len = run_len(c);
                path.push(i);
                out.push(RunLoc {
                    path: path.clone(),
                    pos: *pos,
                    len,
                });
                path.pop();
                *pos += len;
            } else if CONTAINERS.contains(&c.local()) {
                path.push(i);
                go(c, path, pos, out);
                path.pop();
            }
        }
    }
    let mut out = Vec::new();
    go(p, &mut Vec::new(), &mut 0, &mut out);
    out
}

fn para_text(p: &Elem) -> String {
    let mut s = String::new();
    for l in walk_runs(p) {
        if let Some(r) = path_ref(p, &l.path) {
            s.push_str(&run_text(r));
        }
    }
    s
}

/// Split one run's content at character `k`; the run keeps the first part and the second part
/// comes back as a new run with a copy of the properties.
fn split_run(r: &mut Elem, k: usize) -> Option<Elem> {
    let mut acc = 0;
    let mut split_idx = None;
    let mut cut_text: Option<(usize, String, String)> = None;
    for (i, n) in r.children.iter().enumerate() {
        let Node::Elem(c) = n else { continue };
        let l = atom_len(c);
        if acc + l <= k {
            acc += l;
            continue;
        }
        if acc >= k {
            split_idx = Some(i);
        } else if c.is("t") {
            let t = c.deep_text();
            let cut = t.char_indices().nth(k - acc).map_or(t.len(), |(b, _)| b);
            cut_text = Some((i, t[..cut].to_string(), t[cut..].to_string()));
        } else {
            return None;
        }
        break;
    }
    let mut second = Elem {
        name: r.name.clone(),
        attrs: r.attrs.clone(),
        children: Vec::new(),
        self_closed: false,
    };
    if let Some(rpr) = r.child("rPr") {
        second.children.push(Node::Elem(rpr.clone()));
    }
    if let Some((i, a, b)) = cut_text {
        let mut t1 = match &r.children[i] {
            Node::Elem(e) => e.clone(),
            _ => return None,
        };
        let mut t2 = t1.clone();
        t1.children = vec![Node::Text(escape_text(&a))];
        t2.children = vec![Node::Text(escape_text(&b))];
        for t in [&mut t1, &mut t2] {
            t.set_attr("space", "xml", "preserve");
            t.self_closed = false;
        }
        let tail: Vec<Node> = r.children.drain(i + 1..).collect();
        r.children[i] = Node::Elem(t1);
        second.children.push(Node::Elem(t2));
        second.children.extend(tail);
        return Some(second);
    }
    let i = split_idx?;
    second.children.extend(r.children.drain(i..));
    Some(second)
}

/// Make sure a run boundary falls at character `offset` of the paragraph.
fn split_at(p: &mut Elem, offset: usize) {
    let locs = walk_runs(p);
    let Some(l) = locs
        .iter()
        .find(|l| l.pos < offset && offset < l.pos + l.len)
    else {
        return;
    };
    let (last, parent_path) = match l.path.split_last() {
        Some(x) => x,
        None => return,
    };
    let Some(parent) = path_mut(p, parent_path) else {
        return;
    };
    let second = match parent.children.get_mut(*last) {
        Some(Node::Elem(r)) => split_run(r, offset - l.pos),
        _ => None,
    };
    if let Some(s) = second {
        parent.children.insert(last + 1, Node::Elem(s));
    }
}

fn rpr_mut(r: &mut Elem) -> &mut Elem {
    let idx = match r
        .children
        .iter()
        .position(|n| matches!(n, Node::Elem(c) if c.is("rPr")))
    {
        Some(i) => i,
        None => {
            let name = format!("{}:rPr", prefix(&r.name));
            let name = name.trim_start_matches(':').to_string();
            let mut e = Elem::new(&name);
            e.self_closed = false;
            r.children.insert(0, Node::Elem(e));
            0
        }
    };
    match &mut r.children[idx] {
        Node::Elem(e) => e,
        _ => unreachable!("an element was just found or inserted"),
    }
}

fn wname(r: &Elem, l: &str) -> String {
    let p = prefix(&r.name);
    if p.is_empty() {
        l.to_string()
    } else {
        format!("{p}:{l}")
    }
}

fn set_prop(rpr: &mut Elem, l: &str, build: impl FnOnce(&mut Elem)) {
    rpr.children
        .retain(|n| !matches!(n, Node::Elem(c) if c.is(l)));
    let mut e = Elem::new(&wname(rpr, l));
    build(&mut e);
    insert_ordered(rpr, e, RPR_ORDER);
}

fn clear_prop(rpr: &mut Elem, l: &str) {
    rpr.children
        .retain(|n| !matches!(n, Node::Elem(c) if c.is(l)));
}

fn font_name(f: Font) -> &'static str {
    match f {
        Font::Calibri => "Calibri",
        Font::Cambria => "Cambria",
        Font::Arial => "Arial",
        Font::TimesNewRoman => "Times New Roman",
        Font::CourierNew => "Courier New",
    }
}

fn font_of(name: &str) -> Option<Font> {
    match name {
        "Calibri" => Some(Font::Calibri),
        "Cambria" => Some(Font::Cambria),
        "Arial" => Some(Font::Arial),
        "Times New Roman" => Some(Font::TimesNewRoman),
        "Courier New" => Some(Font::CourierNew),
        _ => None,
    }
}

fn apply_format(r: &mut Elem, f: &RunFormat) {
    let rpr = rpr_mut(r);
    rpr.self_closed = false;
    if let Some(b) = f.bold {
        if b {
            set_prop(rpr, "b", |_| {});
        } else {
            set_prop(rpr, "b", |e| {
                e.set_attr("val", prefix(&e.name.clone()), "0")
            });
        }
    }
    if let Some(b) = f.italic {
        if b {
            set_prop(rpr, "i", |_| {});
        } else {
            set_prop(rpr, "i", |e| {
                e.set_attr("val", prefix(&e.name.clone()), "0")
            });
        }
    }
    if let Some(b) = f.underline {
        set_prop(rpr, "u", |e| {
            let p = prefix(&e.name.clone()).to_string();
            e.set_attr("val", &p, if b { "single" } else { "none" })
        });
    }
    if let Some(font) = f.font {
        match font {
            Some(fo) => set_prop(rpr, "rFonts", |e| {
                let p = prefix(&e.name.clone()).to_string();
                for a in ["ascii", "hAnsi", "cs"] {
                    e.set_attr(a, &p, font_name(fo));
                }
            }),
            None => clear_prop(rpr, "rFonts"),
        }
    }
    if let Some(sz) = f.size_pt {
        match sz {
            Some(pt) => {
                for l in ["sz", "szCs"] {
                    set_prop(rpr, l, |e| {
                        let p = prefix(&e.name.clone()).to_string();
                        e.set_attr("val", &p, &(pt as u32 * 2).to_string())
                    });
                }
            }
            None => {
                clear_prop(rpr, "sz");
                clear_prop(rpr, "szCs");
            }
        }
    }
    if let Some(c) = f.color {
        match c {
            Some(c) => set_prop(rpr, "color", |e| {
                let p = prefix(&e.name.clone()).to_string();
                e.set_attr("val", &p, &format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b))
            }),
            None => clear_prop(rpr, "color"),
        }
    }
}

fn delete_text_atoms(r: &mut Elem) {
    r.children
        .retain(|n| !matches!(n, Node::Elem(c) if atom_len(c) > 0 || (c.is("t") && c.deep_text().is_empty())));
}

fn run_is_empty(r: &Elem) -> bool {
    r.children.iter().all(|n| match n {
        Node::Elem(c) => c.is("rPr"),
        Node::Text(t) => t.trim().is_empty(),
        Node::Raw(_) => false,
    })
}

/// A new run holding `text`, with the properties of `src` (if any).
fn make_run(like: &Elem, src_rpr: Option<&Elem>, text: &str) -> Elem {
    let mut r = Elem::new(&wname(like, "r"));
    r.self_closed = false;
    if let Some(p) = src_rpr {
        r.children.push(Node::Elem(p.clone()));
    }
    let mut buf = String::new();
    let flush = |r: &mut Elem, buf: &mut String| {
        if !buf.is_empty() {
            let mut t = Elem::new(&wname(like, "t"));
            t.set_attr("space", "xml", "preserve");
            t.children.push(Node::Text(escape_text(buf)));
            t.self_closed = false;
            r.children.push(Node::Elem(t));
            buf.clear();
        }
    };
    for ch in text.chars() {
        match ch {
            '\n' => {
                flush(&mut r, &mut buf);
                r.children.push(Node::Elem(Elem::new(&wname(like, "br"))));
            }
            '\t' => {
                flush(&mut r, &mut buf);
                r.children.push(Node::Elem(Elem::new(&wname(like, "tab"))));
            }
            c => buf.push(c),
        }
    }
    flush(&mut r, &mut buf);
    r
}

/// Replace characters `start..end` of a paragraph with `text`.
fn replace_in_para(p: &mut Elem, start: usize, end: usize, text: &str) -> Result<(), OoxmlError> {
    let total = para_text(p).chars().count();
    if start > end || end > total {
        return Err(op_err(format!(
            "the span {start}..{end} is outside the text (it has {total} characters)"
        )));
    }
    split_at(p, end);
    split_at(p, start);
    let locs = walk_runs(p);
    let inside: Vec<&RunLoc> = locs
        .iter()
        .filter(|l| l.len > 0 && l.pos >= start && l.pos + l.len <= end)
        .collect();
    // The run the new text looks like.
    let src_path: Option<Vec<usize>> = if start < end {
        inside.first().map(|l| l.path.clone())
    } else {
        locs.iter()
            .rev()
            .find(|l| l.len > 0 && l.pos + l.len == start)
            .or_else(|| locs.iter().find(|l| l.len > 0))
            .map(|l| l.path.clone())
    };
    let src_rpr: Option<Elem> = src_path
        .as_ref()
        .and_then(|sp| path_ref(p, sp))
        .and_then(|r| r.child("rPr").cloned());
    // Delete the text, last run first so earlier paths stay good.
    let del: Vec<Vec<usize>> = inside.iter().map(|l| l.path.clone()).collect();
    for path in del.iter().rev() {
        let (last, parent) = path
            .split_last()
            .ok_or_else(|| op_err("a run has no place"))?;
        let par = path_mut(p, parent).ok_or_else(|| op_err("a run has no place"))?;
        let remove = match par.children.get_mut(*last) {
            Some(Node::Elem(r)) => {
                delete_text_atoms(r);
                run_is_empty(r)
            }
            _ => false,
        };
        if remove {
            par.children.remove(*last);
        }
    }
    if text.is_empty() {
        return Ok(());
    }
    let like = p.clone();
    let new_run = make_run(&like, src_rpr.as_ref(), text);
    // Where it goes: after the run that ends at `start`, else before the first run from there.
    let locs = walk_runs(p);
    let target = locs
        .iter()
        .rev()
        .find(|l| l.len > 0 && l.pos + l.len == start && start > 0)
        .map(|l| (l.path.clone(), 1usize))
        .or_else(|| {
            locs.iter()
                .find(|l| l.pos >= start)
                .map(|l| (l.path.clone(), 0usize))
        });
    match target {
        Some((path, after)) => {
            let (last, parent) = path
                .split_last()
                .ok_or_else(|| op_err("a run has no place"))?;
            let par = path_mut(p, parent).ok_or_else(|| op_err("a run has no place"))?;
            par.children.insert(last + after, Node::Elem(new_run));
        }
        None => p.children.push(Node::Elem(new_run)),
    }
    Ok(())
}

fn format_in_para(p: &mut Elem, start: usize, end: usize, f: &RunFormat) -> Result<(), OoxmlError> {
    let total = para_text(p).chars().count();
    if start > end || end > total {
        return Err(op_err(format!(
            "the span {start}..{end} is outside the text (it has {total} characters)"
        )));
    }
    if start == end {
        return Ok(());
    }
    split_at(p, end);
    split_at(p, start);
    let locs = walk_runs(p);
    for l in locs
        .iter()
        .filter(|l| l.len > 0 && l.pos >= start && l.pos + l.len <= end)
    {
        if let Some(Node::Elem(_)) = None::<Node> {}
        if let Some(r) = path_mut(p, &l.path) {
            apply_format(r, f);
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ the file

struct Built {
    blocks: Vec<Block>,
    /// For each block, the body child indices it came from.
    src: Vec<Vec<usize>>,
}

fn heading_level_of_name(name: &str) -> Option<u8> {
    let n = name.to_ascii_lowercase();
    if n == "title" {
        return Some(1);
    }
    n.strip_prefix("heading ")
        .and_then(|d| d.trim().parse::<u8>().ok())
        .filter(|d| (1..=9).contains(d))
}

impl State {
    fn wp(&self) -> String {
        self.doc
            .root()
            .map(|r| prefix(&r.name).to_string())
            .unwrap_or_default()
    }

    fn style_map(
        &self,
    ) -> (
        HashMap<String, u8>,
        HashMap<String, String>,
        HashMap<String, bool>,
    ) {
        // styleId -> heading level; styleId -> numId; styleId -> is a list style by name
        let mut heads = HashMap::new();
        let mut nums = HashMap::new();
        let mut lists = HashMap::new();
        if let Some(root) = self.styles.as_ref().and_then(|s| s.root()) {
            for s in root.elems().filter(|e| e.is("style")) {
                let Some(id) = s.attr("styleId") else {
                    continue;
                };
                let name = s
                    .child("name")
                    .and_then(|n| n.attr("val"))
                    .unwrap_or_default();
                if s.attr("type").as_deref() == Some("paragraph") {
                    if let Some(l) = heading_level_of_name(&name) {
                        heads.insert(id.clone(), l);
                    }
                    if let Some(nid) = s
                        .child("pPr")
                        .and_then(|p| p.child("numPr"))
                        .and_then(|n| n.child("numId"))
                        .and_then(|n| n.attr("val"))
                    {
                        nums.insert(id.clone(), nid);
                    }
                    let low = name.to_ascii_lowercase();
                    if low.starts_with("list bullet") || low.starts_with("list number") {
                        lists.insert(id.clone(), low.starts_with("list number"));
                    }
                }
            }
        }
        (heads, nums, lists)
    }

    /// Does this list number use a counting format (true) or bullets (false)?
    fn num_is_ordered(&self, num_id: &str) -> Option<bool> {
        let root = self.numbering.as_ref()?.root()?;
        let abs = root
            .elems()
            .find(|e| e.is("num") && e.attr("numId").as_deref() == Some(num_id))?
            .child("abstractNumId")?
            .attr("val")?;
        let a = root.elems().find(|e| {
            e.is("abstractNum") && e.attr("abstractNumId").as_deref() == Some(abs.as_str())
        })?;
        let lvl = a.elems().find(|e| e.is("lvl"))?;
        let fmt = lvl.child("numFmt")?.attr("val")?;
        Some(!matches!(fmt.as_str(), "bullet" | "none"))
    }

    fn heading_style_id(&self, level: u8) -> Option<String> {
        let root = self.styles.as_ref()?.root()?;
        root.elems()
            .filter(|e| e.is("style") && e.attr("type").as_deref() == Some("paragraph"))
            .find(|s| {
                s.child("name")
                    .and_then(|n| n.attr("val"))
                    .is_some_and(|n| n.eq_ignore_ascii_case(&format!("heading {level}")))
            })
            .and_then(|s| s.attr("styleId"))
    }

    fn has_style(&self, id: &str) -> bool {
        self.styles
            .as_ref()
            .and_then(|s| s.root())
            .is_some_and(|r| {
                r.elems()
                    .any(|e| e.is("style") && e.attr("styleId").as_deref() == Some(id))
            })
    }
}

fn read_run_props(r: &Elem) -> Run {
    let mut out = Run::default();
    if let Some(rpr) = r.child("rPr") {
        for c in rpr.elems() {
            match c.local() {
                "b" => out.bold = truthy(c),
                "i" => out.italic = truthy(c),
                "u" => {
                    out.underline = !matches!(
                        c.attr("val").as_deref(),
                        Some("none") | Some("0") | Some("false")
                    )
                }
                "sz" => {
                    out.size_pt = c
                        .attr("val")
                        .and_then(|v| v.parse::<u32>().ok())
                        .map(|h| (h / 2).clamp(1, 255) as u8)
                }
                "color" => {
                    out.color = c.attr("val").and_then(|v| {
                        if v.len() == 6 {
                            let p = |i: usize| u8::from_str_radix(&v[i..i + 2], 16).ok();
                            Some(Rgb {
                                r: p(0)?,
                                g: p(2)?,
                                b: p(4)?,
                            })
                        } else {
                            None
                        }
                    })
                }
                "rFonts" => {
                    out.font = c.attr("ascii").and_then(|n| font_of(&n));
                }
                _ => {}
            }
        }
    }
    out
}

fn link_ok(l: &str) -> bool {
    let lower = l.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https:")
        .or_else(|| lower.strip_prefix("mailto:"));
    matches!(rest, Some(r) if !r.is_empty())
        && !l.chars().any(|c| c.is_control() || c.is_whitespace())
}

impl DocxFile {
    pub fn open(bytes: &[u8]) -> Result<DocxFile, OoxmlError> {
        let mut pkg = Package::open(bytes)?;
        let read_only = pkg.read_only_reason()?;
        let main = main_part(&mut pkg)?;
        let raw = pkg.read_capped(&main, MAX_XML_BYTES)?;
        let doc = Xml::parse(&raw)?;
        let root = doc
            .root()
            .ok_or_else(|| OoxmlError::Malformed("the document is empty".into()))?;
        if root.local() != "document" || root.child("body").is_none() {
            return Err(OoxmlError::Malformed("it is not a Word document".into()));
        }
        let rels_part = rels_name(&main);
        let rels = match pkg.read_xml_opt(&rels_part)? {
            Some(x) => x,
            None => Xml::parse(
                b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"/>",
            )?,
        };
        let mut styles = None;
        let mut numbering = None;
        for r in parse_rels(&rels) {
            if r.external {
                continue;
            }
            let part = resolve(&main, &r.target);
            if kind_is(&r.kind, "styles") && pkg.has(&part) {
                let b = pkg.read_capped(&part, MAX_XML_BYTES)?;
                styles = Some(Xml::parse(&b)?);
            } else if kind_is(&r.kind, "numbering") && pkg.has(&part) {
                let b = pkg.read_capped(&part, MAX_XML_BYTES)?;
                numbering = Some(Xml::parse(&b)?);
            }
        }
        Ok(DocxFile {
            pkg,
            main,
            st: State {
                doc,
                doc_dirty: false,
                rels,
                rels_dirty: false,
                styles,
                styles_dirty: false,
                styles_new: false,
                numbering,
                numbering_dirty: false,
                numbering_new: false,
            },
            read_only,
            media: HashMap::new(),
        })
    }

    pub fn read_only(&self) -> Option<ReadOnlyReason> {
        self.read_only
    }

    /// True once an edit has been applied (not yet saved is not tracked: see `save`).
    pub fn is_edited(&self) -> bool {
        self.st.doc_dirty || self.st.styles_dirty || self.st.numbering_dirty || self.st.rels_dirty
    }

    fn rel_target(&self, id: &str) -> Option<(String, bool)> {
        parse_rels(&self.st.rels)
            .into_iter()
            .find(|r| r.id == id)
            .map(|r| (r.target, r.external))
    }

    fn body(&self) -> Result<&Elem, OoxmlError> {
        self.st
            .doc
            .root()
            .and_then(|r| r.child("body"))
            .ok_or_else(|| OoxmlError::Malformed("the document has no body".into()))
    }

    fn body_mut(&mut self) -> Result<&mut Elem, OoxmlError> {
        self.st
            .doc
            .root_mut()
            .and_then(|r| r.child_mut("body"))
            .ok_or_else(|| OoxmlError::Malformed("the document has no body".into()))
    }

    fn runs_of(&self, p: &Elem) -> Vec<Run> {
        let mut out = Vec::new();
        let locs = walk_runs(p);
        for l in locs {
            let Some(r) = path_ref(p, &l.path) else {
                continue;
            };
            let text = run_text(r);
            if text.is_empty() {
                continue;
            }
            let mut run = read_run_props(r);
            run.text = text;
            // A hyperlink above the run gives it a link.
            if l.path.len() > 1 {
                let mut cur = p;
                for i in &l.path[..l.path.len() - 1] {
                    if let Some(Node::Elem(c)) = cur.children.get(*i) {
                        if c.is("hyperlink") {
                            if let Some(id) = c.attr_full(&format!("{}:id", "r")).or_else(|| {
                                c.attrs
                                    .iter()
                                    .find(|(k, _)| local(k) == "id")
                                    .map(|(_, v)| unescape(v))
                            }) {
                                if let Some((t, true)) = self.rel_target(&id) {
                                    if link_ok(&t) {
                                        run.link = Some(t);
                                    }
                                }
                            }
                        }
                        cur = c;
                    }
                }
            }
            out.push(run);
        }
        normalize_runs(out)
    }

    /// The width of the text area of the page the document ends with, in EMU (the width a
    /// picture's size is read against). A4 with one inch margins when the file does not say.
    fn text_width_emu(&mut self) -> u64 {
        const A4_TEXT: u64 = 5_486_400;
        let Ok(body) = self.body() else {
            return A4_TEXT;
        };
        let Some(sect) = body.child("sectPr") else {
            return A4_TEXT;
        };
        let num = |e: Option<&Elem>, name: &str| -> Option<u64> {
            e?.attr(name).and_then(|v| v.parse::<u64>().ok())
        };
        let w = num(sect.child("pgSz"), "w");
        let mar = sect.child("pgMar");
        match (w, num(mar, "left"), num(mar, "right")) {
            (Some(w), Some(l), Some(r)) if w > l + r + 720 => (w - l - r) * 635,
            _ => A4_TEXT,
        }
    }

    fn image_of(&mut self, p: &Elem) -> Option<(AssetId, String, u8)> {
        // A paragraph with no text that holds one picture.
        fn find_blip(e: &Elem) -> Option<&Elem> {
            for c in e.elems() {
                if c.is("blip") {
                    return Some(c);
                }
                if let Some(b) = find_blip(c) {
                    return Some(b);
                }
            }
            None
        }
        fn find<'a>(e: &'a Elem, l: &str) -> Option<&'a Elem> {
            for c in e.elems() {
                if c.is(l) {
                    return Some(c);
                }
                if let Some(b) = find(c, l) {
                    return Some(b);
                }
            }
            None
        }
        let blip = find_blip(p)?;
        let rid = blip
            .attrs
            .iter()
            .find(|(k, _)| local(k) == "embed")
            .map(|(_, v)| unescape(v))?;
        let (target, external) = self.rel_target(&rid)?;
        if external {
            return None;
        }
        let part = resolve(&self.main, &target);
        let entry = match self.media.get(&part) {
            Some(e) => e.clone(),
            None => {
                let loaded = self
                    .pkg
                    .read_capped(&part, MAX_ASSET_BYTES)
                    .ok()
                    .and_then(|bytes| {
                        let id = AssetId::of(&bytes);
                        // Only pictures the Plutos format accepts (PNG or JPEG, sane size).
                        let probe = Container {
                            kind: Kind::Doc,
                            body: Body::Doc(Document {
                                format_version: FORMAT_VERSION,
                                title: String::new(),
                                page: Page::A4,
                                blocks: vec![Block::Image {
                                    asset: id.clone(),
                                    alt: String::new(),
                                    width_pct: 100,
                                }],
                            }),
                            assets: [(id.clone(), bytes.clone())].into_iter().collect(),
                        };
                        pikko_doc::validate(&probe).ok().map(|_| (id, bytes))
                    });
                self.media.insert(part.clone(), loaded.clone());
                loaded
            }
        };
        let (id, _) = entry?;
        let alt = find(p, "docPr")
            .and_then(|d| d.attr("descr"))
            .unwrap_or_default();
        let text_width = self.text_width_emu();
        let width = find(p, "extent")
            .and_then(|e| e.attr("cx"))
            .and_then(|c| c.parse::<u64>().ok())
            .map(|cx| ((cx * 100) / text_width))
            .map(|w| w.clamp(1, 100) as u8)
            .unwrap_or(100);
        Some((id, alt, width))
    }

    fn build(&mut self) -> Result<Built, OoxmlError> {
        let (heads, nums, lists) = self.st.style_map();
        let body = self.body()?.clone();
        let mut blocks: Vec<Block> = Vec::new();
        let mut src: Vec<Vec<usize>> = Vec::new();
        // The kind of the list being built, to start a new list when it changes.
        let mut open_list: Option<bool> = None;
        for (i, n) in body.children.iter().enumerate() {
            let Node::Elem(e) = n else { continue };
            match e.local() {
                "tbl" => {
                    open_list = None;
                    let mut rows = Vec::new();
                    let mut header_rows = 0u8;
                    let mut still_header = true;
                    for tr in e.elems().filter(|t| t.is("tr")) {
                        let is_head = tr
                            .child("trPr")
                            .is_some_and(|p| p.child("tblHeader").is_some());
                        if is_head && still_header {
                            header_rows = header_rows.saturating_add(1);
                        } else {
                            still_header = false;
                        }
                        let mut cells = Vec::new();
                        for tc in tr.elems().filter(|c| c.is("tc")) {
                            let mut cell: Vec<Run> = Vec::new();
                            for (k, p) in tc.elems().filter(|p| p.is("p")).enumerate() {
                                if k > 0 {
                                    cell.push(Run::plain("\n"));
                                }
                                cell.extend(self.runs_of(p));
                            }
                            cells.push(normalize_runs(cell));
                        }
                        rows.push(cells);
                    }
                    blocks.push(Block::Table { header_rows, rows });
                    src.push(vec![i]);
                }
                "p" => {
                    let ppr = e.child("pPr");
                    let style = ppr
                        .and_then(|p| p.child("pStyle"))
                        .and_then(|s| s.attr("val"));
                    let text = para_text(e);
                    // Page break paragraph.
                    let has_page_br = walk_runs(e).iter().any(|l| {
                        path_ref(e, &l.path).is_some_and(|r| {
                            r.elems()
                                .any(|a| a.is("br") && a.attr("type").as_deref() == Some("page"))
                        })
                    });
                    if has_page_br && text.is_empty() {
                        open_list = None;
                        blocks.push(Block::PageBreak);
                        src.push(vec![i]);
                        continue;
                    }
                    if text.is_empty() {
                        if let Some((asset, alt, width_pct)) = self.image_of(e) {
                            open_list = None;
                            blocks.push(Block::Image {
                                asset,
                                alt,
                                width_pct,
                            });
                            src.push(vec![i]);
                            continue;
                        }
                    }
                    // A list item?
                    let direct = ppr.and_then(|p| p.child("numPr")).map(|n| {
                        n.child("numId")
                            .and_then(|x| x.attr("val"))
                            .unwrap_or_default()
                    });
                    let num_id = match direct {
                        Some(id) => Some(id),
                        None => style.as_ref().and_then(|s| nums.get(s).cloned()),
                    }
                    .filter(|id| id != "0");
                    let ordered = match &num_id {
                        Some(id) => self.st.num_is_ordered(id),
                        None => style.as_ref().and_then(|s| lists.get(s).copied()),
                    };
                    let is_list =
                        num_id.is_some() || style.as_ref().is_some_and(|s| lists.contains_key(s));
                    if is_list {
                        let ordered = ordered.unwrap_or(false);
                        let runs = self.runs_of(e);
                        if open_list == Some(ordered)
                            && let Some(Block::List { items, .. }) = blocks.last_mut()
                        {
                            items.push(runs);
                            if let Some(s) = src.last_mut() {
                                s.push(i);
                            }
                        } else {
                            blocks.push(Block::List {
                                ordered,
                                items: vec![runs],
                            });
                            src.push(vec![i]);
                            open_list = Some(ordered);
                        }
                        continue;
                    }
                    open_list = None;
                    let runs = self.runs_of(e);
                    if let Some(level) = style.as_ref().and_then(|s| heads.get(s)) {
                        blocks.push(Block::Heading {
                            level: (*level).clamp(1, 3),
                            runs,
                        });
                    } else {
                        let align = match ppr
                            .and_then(|p| p.child("jc"))
                            .and_then(|j| j.attr("val"))
                            .as_deref()
                        {
                            Some("center") => Align::Center,
                            Some("right") | Some("end") => Align::Right,
                            Some("both") | Some("distribute") => Align::Justify,
                            _ => Align::Left,
                        };
                        blocks.push(Block::Paragraph { align, runs });
                    }
                    src.push(vec![i]);
                }
                _ => {}
            }
        }
        Ok(Built { blocks, src })
    }

    fn page(&self) -> Page {
        let w = self
            .body()
            .ok()
            .and_then(|b| {
                b.child("sectPr")
                    .and_then(|s| s.child("pgSz"))
                    .and_then(|p| p.attr("w"))
            })
            .and_then(|w| w.parse::<u32>().ok());
        match w {
            Some(12240) => Page::Letter,
            _ => Page::A4,
        }
    }

    /// The document as a Plutos `Document`, and its pictures.
    pub fn view(&mut self) -> Result<(Document, BTreeMap<AssetId, Vec<u8>>), OoxmlError> {
        let built = self.build()?;
        if built.blocks.len() > MAX_BLOCKS {
            return Err(OoxmlError::TooBig("it has more than 5000 blocks"));
        }
        let mut assets = BTreeMap::new();
        for b in &built.blocks {
            if let Block::Image { asset, .. } = b {
                if let Some((_, bytes)) = self.media.values().flatten().find(|(id, _)| id == asset)
                {
                    assets.insert(asset.clone(), bytes.clone());
                }
            }
        }
        let title = self
            .pkg
            .read_xml_opt("docProps/core.xml")
            .ok()
            .flatten()
            .and_then(|x| {
                x.root()
                    .and_then(|r| r.elems().find(|e| e.is("title")).map(|t| t.deep_text()))
            })
            .unwrap_or_default();
        Ok((
            Document {
                format_version: FORMAT_VERSION,
                title: if title.is_empty() {
                    "Untitled".into()
                } else {
                    title
                },
                page: self.page(),
                blocks: built.blocks,
            },
            assets,
        ))
    }

    /// Headers, footers and comments. They stay in the file as they are.
    pub fn info(&mut self) -> Result<DocxInfo, OoxmlError> {
        let mut info = DocxInfo {
            read_only: self.read_only,
            ..DocxInfo::default()
        };
        for r in parse_rels(&self.st.rels) {
            if r.external {
                continue;
            }
            let part = resolve(&self.main, &r.target);
            let kind = if kind_is(&r.kind, "header") {
                1
            } else if kind_is(&r.kind, "footer") {
                2
            } else if kind_is(&r.kind, "comments") {
                3
            } else {
                continue;
            };
            let Ok(b) = self.pkg.read_capped(&part, MAX_XML_BYTES) else {
                continue;
            };
            let Ok(x) = Xml::parse(&b) else { continue };
            let Some(root) = x.root() else { continue };
            match kind {
                1 | 2 => {
                    let text: Vec<String> = root
                        .elems()
                        .filter(|e| e.is("p"))
                        .map(para_text)
                        .filter(|t| !t.trim().is_empty())
                        .collect();
                    let t = text.join("\n");
                    if !t.is_empty() {
                        if kind == 1 {
                            info.headers.push(t);
                        } else {
                            info.footers.push(t);
                        }
                    }
                }
                _ => {
                    for c in root.elems().filter(|e| e.is("comment")) {
                        let text: Vec<String> =
                            c.elems().filter(|e| e.is("p")).map(para_text).collect();
                        info.comments.push(Comment {
                            author: c.attr("author").unwrap_or_default(),
                            text: text.join("\n"),
                        });
                    }
                }
            }
        }
        Ok(info)
    }

    // -------------------------------------------------------------- editing

    fn ensure_writable(&self) -> Result<(), OoxmlError> {
        match self.read_only {
            Some(r) => Err(OoxmlError::ReadOnly(r)),
            None => Ok(()),
        }
    }

    /// Apply operations. All or none: if one fails the file is as it was.
    pub fn apply_ops(&mut self, ops: &[DocOp]) -> Result<Vec<DocChange>, OoxmlError> {
        self.ensure_writable()?;
        if ops.len() > crate::ops::MAX_OPS {
            return Err(op_err("more than 200 operations at once"));
        }
        let backup = self.st.clone();
        match self.apply_inner(ops) {
            Ok(c) => Ok(c),
            Err(e) => {
                self.st = backup;
                Err(e)
            }
        }
    }

    fn apply_inner(&mut self, ops: &[DocOp]) -> Result<Vec<DocChange>, OoxmlError> {
        let mut changes = Vec::new();
        let mut before = self.build()?;
        for (i, op) in ops.iter().enumerate() {
            self.apply_one(op, &before)?;
            self.st.doc_dirty = true;
            let after = self.build()?;
            if after.blocks.len() > MAX_BLOCKS {
                return Err(op_err("the document would have more than 5000 blocks"));
            }
            if let Some(c) = diff_blocks(i, &before.blocks, &after.blocks) {
                changes.push(c);
            }
            before = after;
        }
        Ok(changes)
    }

    /// Body child index paths of the paragraphs a (block, part) names.
    fn para_paths(
        &self,
        built: &Built,
        block: usize,
        part: Part,
    ) -> Result<Vec<Vec<usize>>, OoxmlError> {
        let b = built.blocks.get(block).ok_or_else(|| {
            op_err(format!(
                "there is no block {block} (the document has {})",
                built.blocks.len()
            ))
        })?;
        let src = &built.src[block];
        match (b, part) {
            (Block::Paragraph { .. } | Block::Heading { .. }, Part::Whole) => {
                Ok(vec![vec![src[0]]])
            }
            (Block::List { .. }, Part::Whole) => Ok(src.iter().map(|i| vec![*i]).collect()),
            (Block::List { .. }, Part::Item(k)) => src
                .get(k)
                .map(|i| vec![vec![*i]])
                .ok_or_else(|| op_err("that list has no such item")),
            (Block::Table { .. }, Part::Cell { row, col }) => {
                let tbl = self
                    .body()?
                    .children
                    .get(src[0])
                    .and_then(|n| if let Node::Elem(e) = n { Some(e) } else { None })
                    .ok_or_else(|| op_err("the table is gone"))?;
                let (ri, tr) = tbl
                    .children
                    .iter()
                    .enumerate()
                    .filter_map(|(i, n)| match n {
                        Node::Elem(e) if e.is("tr") => Some((i, e)),
                        _ => None,
                    })
                    .nth(row)
                    .ok_or_else(|| op_err("that table has no such cell"))?;
                let (ci, tc) = tr
                    .children
                    .iter()
                    .enumerate()
                    .filter_map(|(i, n)| match n {
                        Node::Elem(e) if e.is("tc") => Some((i, e)),
                        _ => None,
                    })
                    .nth(col)
                    .ok_or_else(|| op_err("that table has no such cell"))?;
                let paras: Vec<Vec<usize>> = tc
                    .children
                    .iter()
                    .enumerate()
                    .filter_map(|(i, n)| match n {
                        Node::Elem(e) if e.is("p") => Some(vec![src[0], ri, ci, i]),
                        _ => None,
                    })
                    .collect();
                if paras.is_empty() {
                    return Err(op_err("that table cell has no paragraph"));
                }
                Ok(paras)
            }
            (Block::Table { .. }, _) => Err(op_err("name a table cell to edit its text")),
            (Block::Image { .. } | Block::PageBreak, _) => {
                Err(op_err("that block has no text to edit"))
            }
            _ => Err(op_err("that part does not belong to this kind of block")),
        }
    }

    fn edit_para(
        &mut self,
        built: &Built,
        block: usize,
        part: Part,
        start: usize,
        end: usize,
        f: &dyn Fn(&mut Elem, usize, usize) -> Result<(), OoxmlError>,
    ) -> Result<(), OoxmlError> {
        let paths = self.para_paths(built, block, part)?;
        let body = self.body_mut()?;
        let lens: Vec<usize> = paths
            .iter()
            .map(|p| path_ref(body, p).map_or(0, |e| para_text(e).chars().count()))
            .collect();
        let (pi, s, e) = locate(&lens, start, end)?;
        let p = path_mut(body, &paths[pi]).ok_or_else(|| op_err("a paragraph is gone"))?;
        f(p, s, e)
    }

    fn apply_one(&mut self, op: &DocOp, built: &Built) -> Result<(), OoxmlError> {
        match op {
            DocOp::InsertText {
                block,
                part,
                offset,
                text,
            } => self.edit_para(built, *block, *part, *offset, *offset, &|p, s, e| {
                replace_in_para(p, s, e, text)
            }),
            DocOp::ReplaceRange { range, text } => self.edit_para(
                built,
                range.block,
                range.part,
                range.start,
                range.end,
                &|p, s, e| replace_in_para(p, s, e, text),
            ),
            DocOp::FormatRange { range, format } => self.edit_para(
                built,
                range.block,
                range.part,
                range.start,
                range.end,
                &|p, s, e| format_in_para(p, s, e, format),
            ),
            DocOp::InsertBlock { at, block } => self.insert_block(built, *at, block),
            DocOp::DeleteBlock { block } => {
                let src = built
                    .src
                    .get(*block)
                    .ok_or_else(|| op_err(format!("there is no block {block}")))?
                    .clone();
                let body = self.body_mut()?;
                for i in &src {
                    if let Some(Node::Elem(e)) = body.children.get(*i)
                        && e.child("pPr").is_some_and(|p| p.child("sectPr").is_some())
                    {
                        return Err(op_err("that paragraph ends a section of the document"));
                    }
                }
                for i in src.iter().rev() {
                    body.children.remove(*i);
                }
                Ok(())
            }
            DocOp::InsertTableRow { block, at, cells } => {
                self.insert_row(built, *block, *at, cells)
            }
            DocOp::SetHeading { block, level } => self.set_heading(built, *block, *level),
            DocOp::SetAlign { block, align } => {
                let b = built
                    .blocks
                    .get(*block)
                    .ok_or_else(|| op_err(format!("there is no block {block}")))?;
                if !matches!(b, Block::Paragraph { .. }) {
                    return Err(op_err("only a paragraph can be lined up"));
                }
                let idx = built.src[*block][0];
                let body = self.body_mut()?;
                let Some(Node::Elem(p)) = body.children.get_mut(idx) else {
                    return Err(op_err("the paragraph is gone"));
                };
                let val = match align {
                    Align::Left => None,
                    Align::Center => Some("center"),
                    Align::Right => Some("right"),
                    Align::Justify => Some("both"),
                };
                let ppr = ppr_mut(p);
                ppr.children
                    .retain(|n| !matches!(n, Node::Elem(c) if c.is("jc")));
                if let Some(v) = val {
                    let mut jc = Elem::new(&wname(ppr, "jc"));
                    let pf = prefix(&jc.name.clone()).to_string();
                    jc.set_attr("val", &pf, v);
                    insert_ordered(ppr, jc, PPR_ORDER);
                }
                Ok(())
            }
        }
    }

    fn set_heading(&mut self, built: &Built, block: usize, level: u8) -> Result<(), OoxmlError> {
        let b = built
            .blocks
            .get(block)
            .ok_or_else(|| op_err(format!("there is no block {block}")))?;
        if !matches!(b, Block::Paragraph { .. } | Block::Heading { .. }) {
            return Err(op_err(
                "only a paragraph or heading can be set as a heading",
            ));
        }
        if level > 3 {
            return Err(op_err("a heading level is 1, 2 or 3"));
        }
        let style_id = if level == 0 {
            None
        } else {
            Some(self.ensure_heading_style(level))
        };
        let idx = built.src[block][0];
        let body = self.body_mut()?;
        let Some(Node::Elem(p)) = body.children.get_mut(idx) else {
            return Err(op_err("the paragraph is gone"));
        };
        let ppr = ppr_mut(p);
        ppr.children
            .retain(|n| !matches!(n, Node::Elem(c) if c.is("pStyle")));
        if let Some(id) = style_id {
            let mut ps = Elem::new(&wname(ppr, "pStyle"));
            let pf = prefix(&ps.name.clone()).to_string();
            ps.set_attr("val", &pf, &id);
            insert_ordered(ppr, ps, PPR_ORDER);
        }
        Ok(())
    }

    fn ensure_heading_style(&mut self, level: u8) -> String {
        if let Some(id) = self.st.heading_style_id(level) {
            return id;
        }
        let id = format!("Heading{level}");
        let present = self.st.has_style(&id);
        if self.st.styles.is_none() {
            self.create_styles_part();
        }
        if let Some(styles) = self.st.styles.as_mut() {
            if !present {
                let sizes = [32u32, 26, 24];
                let xml = format!(
                    "<w:style xmlns:w=\"{NS_W}\" w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"heading {level}\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before=\"240\" w:after=\"60\"/><w:outlineLvl w:val=\"{}\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"{}\"/></w:rPr></w:style>",
                    level - 1,
                    sizes[(level - 1) as usize]
                );
                if let Ok(x) = Xml::parse(xml.as_bytes()) {
                    if let Some(mut el) = x.root().cloned() {
                        // Use the prefix this styles part already uses.
                        let sp = styles
                            .root()
                            .map(|r| prefix(&r.name).to_string())
                            .unwrap_or_default();
                        rename_prefix(&mut el, "w", &sp);
                        el.attrs.retain(|(k, _)| k != "xmlns:w");
                        if let Some(root) = styles.root_mut() {
                            root.children.push(Node::Elem(el));
                        }
                        self.st.styles_dirty = true;
                    }
                }
            }
        }
        id
    }

    /// A file with no styles part gets a small one, so a heading is a real heading.
    fn create_styles_part(&mut self) {
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:styles xmlns:w=\"{NS_W}\"><w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style></w:styles>"
        );
        let Ok(x) = Xml::parse(xml.as_bytes()) else {
            return;
        };
        self.st.styles = Some(x);
        self.st.styles_new = true;
        let mut max = 0u32;
        if let Some(root) = self.st.rels.root() {
            for e in root.elems() {
                if let Some(d) = e
                    .attr("Id")
                    .and_then(|i| i.strip_prefix("rId").and_then(|d| d.parse::<u32>().ok()))
                {
                    max = max.max(d);
                }
            }
        }
        let e = Elem::new("Relationship")
            .with_attr("Id", &format!("rId{}", max + 1))
            .with_attr("Type", REL_STYLES)
            .with_attr("Target", "styles.xml");
        if let Some(r) = self.st.rels.root_mut() {
            r.children.push(Node::Elem(e));
        }
        self.st.rels_dirty = true;
    }

    fn insert_pos(&self, built: &Built, at: usize) -> Result<usize, OoxmlError> {
        let body = self.body()?;
        if at < built.src.len() {
            Ok(built.src[at][0])
        } else if at == built.src.len() {
            Ok(body
                .children
                .iter()
                .position(|n| matches!(n, Node::Elem(e) if e.is("sectPr")))
                .unwrap_or(body.children.len()))
        } else {
            Err(op_err("there is no such place to insert a block"))
        }
    }

    fn insert_block(&mut self, built: &Built, at: usize, block: &Block) -> Result<(), OoxmlError> {
        check_new_block(block)?;
        let pos = self.insert_pos(built, at)?;
        let block = normalize_block(block.clone());
        let nodes = self.render_block(&block)?;
        let body = self.body_mut()?;
        for (k, n) in nodes.into_iter().enumerate() {
            body.children.insert(pos + k, Node::Elem(n));
        }
        Ok(())
    }

    fn render_runs(&mut self, runs: &[Run]) -> Result<Vec<Node>, OoxmlError> {
        let wp = self.st.wp();
        let w = |l: &str| {
            if wp.is_empty() {
                l.to_string()
            } else {
                format!("{wp}:{l}")
            }
        };
        let like = Elem::new(&w("p"));
        let mut out: Vec<Node> = Vec::new();
        for r in runs {
            if r.text.is_empty() {
                continue;
            }
            let mut rpr = Elem::new(&w("rPr"));
            rpr.self_closed = false;
            let f = RunFormat {
                bold: r.bold.then_some(true),
                italic: r.italic.then_some(true),
                underline: r.underline.then_some(true),
                font: r.font.map(Some),
                size_pt: r.size_pt.map(Some),
                color: r.color.map(Some),
            };
            let mut holder = Elem::new(&w("r"));
            holder.children.push(Node::Elem(rpr));
            apply_format(&mut holder, &f);
            let rpr = holder.child("rPr").cloned();
            let has_props = rpr.as_ref().is_some_and(|p| !p.children.is_empty());
            let run = make_run(&like, if has_props { rpr.as_ref() } else { None }, &r.text);
            if let Some(url) = &r.link {
                let rid = self.add_link_rel(url)?;
                let rp = self.rel_prefix();
                let mut h = Elem::new(&w("hyperlink"));
                h.attrs.push((format!("{rp}:id"), rid));
                h.self_closed = false;
                h.children.push(Node::Elem(run));
                out.push(Node::Elem(h));
            } else {
                out.push(Node::Elem(run));
            }
        }
        Ok(out)
    }

    fn rel_prefix(&self) -> String {
        self.st
            .doc
            .root()
            .and_then(|r| {
                r.attrs.iter().find_map(|(k, v)| {
                    (v.ends_with("/officeDocument/2006/relationships"))
                        .then(|| k.strip_prefix("xmlns:").map(str::to_string))
                        .flatten()
                })
            })
            .unwrap_or_else(|| "r".to_string())
    }

    fn add_link_rel(&mut self, url: &str) -> Result<String, OoxmlError> {
        let mut max = 0u32;
        if let Some(root) = self.st.rels.root() {
            for e in root.elems() {
                if e.attr("Type").as_deref() == Some(REL_HYPERLINK)
                    && e.attr("Target").as_deref() == Some(url)
                    && e.attr("TargetMode").as_deref() == Some("External")
                {
                    if let Some(id) = e.attr("Id") {
                        return Ok(id);
                    }
                }
                if let Some(d) = e
                    .attr("Id")
                    .and_then(|i| i.strip_prefix("rId").and_then(|d| d.parse::<u32>().ok()))
                {
                    max = max.max(d);
                }
            }
        }
        let id = format!("rId{}", max + 1);
        let e = Elem::new("Relationship")
            .with_attr("Id", &id)
            .with_attr("Type", REL_HYPERLINK)
            .with_attr("Target", url)
            .with_attr("TargetMode", "External");
        self.st
            .rels
            .root_mut()
            .ok_or_else(|| OoxmlError::Malformed("relationships have no root".into()))?
            .children
            .push(Node::Elem(e));
        self.st.rels_dirty = true;
        Ok(id)
    }

    fn para_elem(
        &mut self,
        runs: &[Run],
        style: Option<&str>,
        align: Option<&str>,
        num: Option<&str>,
    ) -> Result<Elem, OoxmlError> {
        let wp = self.st.wp();
        let w = |l: &str| {
            if wp.is_empty() {
                l.to_string()
            } else {
                format!("{wp}:{l}")
            }
        };
        let mut p = Elem::new(&w("p"));
        p.self_closed = false;
        let mut ppr = Elem::new(&w("pPr"));
        ppr.self_closed = false;
        if let Some(s) = style {
            let mut e = Elem::new(&w("pStyle"));
            e.set_attr("val", &wp, s);
            insert_ordered(&mut ppr, e, PPR_ORDER);
        }
        if let Some(n) = num {
            let mut np = Elem::new(&w("numPr"));
            np.self_closed = false;
            let mut il = Elem::new(&w("ilvl"));
            il.set_attr("val", &wp, "0");
            let mut ni = Elem::new(&w("numId"));
            ni.set_attr("val", &wp, n);
            np.children.push(Node::Elem(il));
            np.children.push(Node::Elem(ni));
            insert_ordered(&mut ppr, np, PPR_ORDER);
        }
        if let Some(a) = align {
            let mut e = Elem::new(&w("jc"));
            e.set_attr("val", &wp, a);
            insert_ordered(&mut ppr, e, PPR_ORDER);
        }
        if !ppr.children.is_empty() {
            p.children.push(Node::Elem(ppr));
        }
        p.children.extend(self.render_runs(runs)?);
        Ok(p)
    }

    fn render_block(&mut self, b: &Block) -> Result<Vec<Elem>, OoxmlError> {
        let wp = self.st.wp();
        let w = |l: &str| {
            if wp.is_empty() {
                l.to_string()
            } else {
                format!("{wp}:{l}")
            }
        };
        match b {
            Block::Heading { level, runs } => {
                let id = self.ensure_heading_style(*level);
                Ok(vec![self.para_elem(runs, Some(&id), None, None)?])
            }
            Block::Paragraph { align, runs } => {
                let a = match align {
                    Align::Left => None,
                    Align::Center => Some("center"),
                    Align::Right => Some("right"),
                    Align::Justify => Some("both"),
                };
                Ok(vec![self.para_elem(runs, None, a, None)?])
            }
            Block::List { ordered, items } => {
                let num = self.ensure_list_num(*ordered)?;
                let lp = self
                    .st
                    .has_style("ListParagraph")
                    .then_some("ListParagraph");
                items
                    .iter()
                    .map(|it| self.para_elem(it, lp, None, Some(&num)))
                    .collect()
            }
            Block::PageBreak => {
                let mut p = Elem::new(&w("p"));
                p.self_closed = false;
                let mut r = Elem::new(&w("r"));
                r.self_closed = false;
                let mut br = Elem::new(&w("br"));
                br.set_attr("type", &wp, "page");
                r.children.push(Node::Elem(br));
                p.children.push(Node::Elem(r));
                Ok(vec![p])
            }
            Block::Table { header_rows, rows } => {
                let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
                let mut tbl = Elem::new(&w("tbl"));
                tbl.self_closed = false;
                let mut pr = Elem::new(&w("tblPr"));
                pr.self_closed = false;
                if self.st.has_style("TableGrid") {
                    let mut s = Elem::new(&w("tblStyle"));
                    s.set_attr("val", &wp, "TableGrid");
                    pr.children.push(Node::Elem(s));
                }
                let mut tw = Elem::new(&w("tblW"));
                tw.set_attr("w", &wp, "0");
                tw.set_attr("type", &wp, "auto");
                pr.children.push(Node::Elem(tw));
                if !self.st.has_style("TableGrid") {
                    let mut bd = Elem::new(&w("tblBorders"));
                    bd.self_closed = false;
                    for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
                        let mut e = Elem::new(&w(side));
                        e.set_attr("val", &wp, "single");
                        e.set_attr("sz", &wp, "4");
                        e.set_attr("space", &wp, "0");
                        e.set_attr("color", &wp, "auto");
                        bd.children.push(Node::Elem(e));
                    }
                    pr.children.push(Node::Elem(bd));
                }
                tbl.children.push(Node::Elem(pr));
                let mut grid = Elem::new(&w("tblGrid"));
                grid.self_closed = false;
                for _ in 0..ncols {
                    let mut g = Elem::new(&w("gridCol"));
                    g.set_attr("w", &wp, &(9000 / ncols).to_string());
                    grid.children.push(Node::Elem(g));
                }
                tbl.children.push(Node::Elem(grid));
                for (ri, row) in rows.iter().enumerate() {
                    let mut tr = Elem::new(&w("tr"));
                    tr.self_closed = false;
                    if ri < *header_rows as usize {
                        let mut trp = Elem::new(&w("trPr"));
                        trp.self_closed = false;
                        trp.children.push(Node::Elem(Elem::new(&w("tblHeader"))));
                        tr.children.push(Node::Elem(trp));
                    }
                    for ci in 0..ncols {
                        let runs = row.get(ci).cloned().unwrap_or_default();
                        let mut tc = Elem::new(&w("tc"));
                        tc.self_closed = false;
                        let mut tcp = Elem::new(&w("tcPr"));
                        tcp.self_closed = false;
                        let mut tcw = Elem::new(&w("tcW"));
                        tcw.set_attr("w", &wp, &(9000 / ncols).to_string());
                        tcw.set_attr("type", &wp, "dxa");
                        tcp.children.push(Node::Elem(tcw));
                        tc.children.push(Node::Elem(tcp));
                        tc.children
                            .push(Node::Elem(self.para_elem(&runs, None, None, None)?));
                        tr.children.push(Node::Elem(tc));
                    }
                    tbl.children.push(Node::Elem(tr));
                }
                // Word wants a paragraph after a table at the end of the body or between tables.
                Ok(vec![tbl])
            }
            Block::Image { .. } => Err(op_err(
                "adding a picture to a document is not supported yet",
            )),
        }
    }

    fn ensure_list_num(&mut self, ordered: bool) -> Result<String, OoxmlError> {
        // Look for an existing list of this kind.
        let existing: Vec<String> = {
            let root = self.st.numbering.as_ref().and_then(|n| n.root());
            root.map(|r| {
                r.elems()
                    .filter(|e| e.is("num"))
                    .filter_map(|e| e.attr("numId"))
                    .collect()
            })
            .unwrap_or_default()
        };
        for id in &existing {
            if self.st.num_is_ordered(id) == Some(ordered) {
                return Ok(id.clone());
            }
        }
        if self.st.numbering.is_none() {
            let x = Xml::parse(
                format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:numbering xmlns:w=\"{NS_W}\"></w:numbering>").as_bytes(),
            )?;
            self.st.numbering = Some(x);
            self.st.numbering_new = true;
            // The document needs a relationship to it.
            let mut max = 0u32;
            if let Some(root) = self.st.rels.root() {
                for e in root.elems() {
                    if let Some(d) = e
                        .attr("Id")
                        .and_then(|i| i.strip_prefix("rId").and_then(|d| d.parse::<u32>().ok()))
                    {
                        max = max.max(d);
                    }
                }
            }
            let e = Elem::new("Relationship")
                .with_attr("Id", &format!("rId{}", max + 1))
                .with_attr("Type", REL_NUMBERING)
                .with_attr("Target", "numbering.xml");
            self.st
                .rels
                .root_mut()
                .ok_or_else(|| OoxmlError::Malformed("relationships have no root".into()))?
                .children
                .push(Node::Elem(e));
            self.st.rels_dirty = true;
        }
        let num = self
            .st
            .numbering
            .as_mut()
            .ok_or_else(|| op_err("no numbering"))?;
        let root = num
            .root_mut()
            .ok_or_else(|| op_err("numbering has no root"))?;
        let wp = prefix(&root.name).to_string();
        let w = |l: &str| {
            if wp.is_empty() {
                l.to_string()
            } else {
                format!("{wp}:{l}")
            }
        };
        let next = |root: &Elem, kind: &str, attr: &str| {
            root.elems()
                .filter(|e| e.is(kind))
                .filter_map(|e| e.attr(attr).and_then(|v| v.parse::<u32>().ok()))
                .max()
                .map_or(1, |m| m + 1)
        };
        let abs_id = next(root, "abstractNum", "abstractNumId");
        let num_id = next(root, "num", "numId");
        let mut abs = Elem::new(&w("abstractNum"));
        abs.set_attr("abstractNumId", &wp, &abs_id.to_string());
        abs.self_closed = false;
        let mut lvl = Elem::new(&w("lvl"));
        lvl.set_attr("ilvl", &wp, "0");
        lvl.self_closed = false;
        let mut start = Elem::new(&w("start"));
        start.set_attr("val", &wp, "1");
        let mut fmt = Elem::new(&w("numFmt"));
        fmt.set_attr("val", &wp, if ordered { "decimal" } else { "bullet" });
        let mut text = Elem::new(&w("lvlText"));
        text.set_attr("val", &wp, if ordered { "%1." } else { "\u{2022}" });
        let mut jc = Elem::new(&w("lvlJc"));
        jc.set_attr("val", &wp, "left");
        let mut ppr = Elem::new(&w("pPr"));
        ppr.self_closed = false;
        let mut ind = Elem::new(&w("ind"));
        ind.set_attr("left", &wp, "720");
        ind.set_attr("hanging", &wp, "360");
        ppr.children.push(Node::Elem(ind));
        for e in [start, fmt, text, jc, ppr] {
            lvl.children.push(Node::Elem(e));
        }
        abs.children.push(Node::Elem(lvl));
        let at = root
            .children
            .iter()
            .position(|n| matches!(n, Node::Elem(e) if e.is("num")))
            .unwrap_or(root.children.len());
        root.children.insert(at, Node::Elem(abs));
        let mut n = Elem::new(&w("num"));
        n.set_attr("numId", &wp, &num_id.to_string());
        n.self_closed = false;
        let mut an = Elem::new(&w("abstractNumId"));
        an.set_attr("val", &wp, &abs_id.to_string());
        n.children.push(Node::Elem(an));
        root.children.push(Node::Elem(n));
        self.st.numbering_dirty = true;
        Ok(num_id.to_string())
    }

    fn insert_row(
        &mut self,
        built: &Built,
        block: usize,
        at: usize,
        cells: &[String],
    ) -> Result<(), OoxmlError> {
        let b = built
            .blocks
            .get(block)
            .ok_or_else(|| op_err(format!("there is no block {block}")))?;
        let Block::Table { header_rows, rows } = b else {
            return Err(op_err("that block is not a table"));
        };
        if rows.is_empty() {
            return Err(op_err("that table has no rows"));
        }
        if at > rows.len() {
            return Err(op_err("there is no such place to insert a row"));
        }
        if at < *header_rows as usize {
            return Err(op_err("a row cannot go inside the header rows"));
        }
        let tidx = built.src[block][0];
        let tbl = match self.body_mut()?.children.get_mut(tidx) {
            Some(Node::Elem(e)) => e,
            _ => return Err(op_err("the table is gone")),
        };
        let tr_idx: Vec<usize> = tbl
            .children
            .iter()
            .enumerate()
            .filter_map(|(i, n)| matches!(n, Node::Elem(e) if e.is("tr")).then_some(i))
            .collect();
        let (template_i, is_header) = if at < tr_idx.len() {
            (tr_idx[at], false)
        } else {
            (
                tr_idx[tr_idx.len() - 1],
                tr_idx.len() <= *header_rows as usize,
            )
        };
        let Node::Elem(template) = tbl.children[template_i].clone() else {
            return Err(op_err("the table is gone"));
        };
        let mut row = template;
        if let Some(trpr) = row.child_mut("trPr") {
            trpr.children
                .retain(|n| !matches!(n, Node::Elem(c) if c.is("tblHeader")));
        }
        let ncols = row.elems().filter(|c| c.is("tc")).count();
        if cells.len() > ncols {
            return Err(op_err("the row has more cells than the table has columns"));
        }
        let mut ci = 0;
        for n in row.children.iter_mut() {
            let Node::Elem(tc) = n else { continue };
            if !tc.is("tc") {
                continue;
            }
            let text = cells.get(ci).map_or("", String::as_str);
            ci += 1;
            // Keep the cell's own properties and its first paragraph's; empty the rest.
            let first_p = tc.elems().find(|e| e.is("p")).cloned();
            let mut p = first_p.unwrap_or_else(|| Elem::new(&wname(tc, "p")));
            let src_rpr = if is_header {
                None
            } else {
                walk_runs(&p)
                    .iter()
                    .find(|l| l.len > 0)
                    .and_then(|l| path_ref(&p, &l.path))
                    .and_then(|r| r.child("rPr").cloned())
            };
            p.children
                .retain(|n| matches!(n, Node::Elem(e) if e.is("pPr")));
            p.self_closed = false;
            if !text.is_empty() {
                let like = p.clone();
                p.children
                    .push(Node::Elem(make_run(&like, src_rpr.as_ref(), text)));
            }
            tc.children
                .retain(|n| matches!(n, Node::Elem(e) if e.is("tcPr")));
            tc.children.push(Node::Elem(p));
        }
        let insert_at = if at < tr_idx.len() {
            tr_idx[at]
        } else {
            tr_idx[tr_idx.len() - 1] + 1
        };
        tbl.children.insert(insert_at, Node::Elem(row));
        Ok(())
    }

    /// Change the document to match `new`, given what `old` was when it was opened. Only the
    /// blocks that differ are touched. If the result would not read back as `new` (some
    /// formatting Word files cannot hold here), nothing is changed and the error says so.
    pub fn apply_view(
        &mut self,
        old: &Document,
        new: &Document,
    ) -> Result<Vec<DocChange>, OoxmlError> {
        self.ensure_writable()?;
        let ops = crate::sync::doc_ops(&old.blocks, &new.blocks)?;
        let unsupported = || {
            OoxmlError::Unsupported(
                "Some of these changes can't be saved into a Word file yet. Use Save as Plutos format to keep them."
                    .into(),
            )
        };
        if ops.is_empty() {
            if crate::ops::normalize_blocks(&old.blocks)
                == crate::ops::normalize_blocks(&new.blocks)
            {
                return Ok(Vec::new());
            }
            return Err(unsupported());
        }
        let backup = self.st.clone();
        let result = (|| {
            let changes = self.apply_inner(&ops)?;
            let built = self.build()?;
            if built.blocks != crate::ops::normalize_blocks(&new.blocks) {
                return Err(unsupported());
            }
            Ok(changes)
        })();
        if result.is_err() {
            self.st = backup;
        }
        result
    }

    /// The file as bytes. With no edit this is the file as it was opened, byte for byte.
    pub fn save(&mut self) -> Result<Vec<u8>, OoxmlError> {
        self.ensure_writable()?;
        if self.st.doc_dirty {
            self.pkg.set_xml(&self.main.clone(), &self.st.doc);
        }
        if self.st.rels_dirty {
            self.pkg.set_xml(&rels_name(&self.main), &self.st.rels);
        }
        if self.st.styles_dirty {
            let name = self
                .part_of("styles")
                .ok_or_else(|| OoxmlError::Malformed("styles part lost".into()))?;
            if let Some(s) = &self.st.styles {
                self.pkg.set_xml(&name, s);
            }
            if self.st.styles_new {
                add_override(&mut self.pkg, &name, CT_STYLES)?;
            }
        }
        if self.st.numbering_dirty {
            let name = self.part_of("numbering").unwrap_or_else(|| {
                let dir = self.main.rsplit_once('/').map_or("", |(d, _)| d);
                if dir.is_empty() {
                    "numbering.xml".into()
                } else {
                    format!("{dir}/numbering.xml")
                }
            });
            if let Some(n) = &self.st.numbering {
                self.pkg.set_xml(&name, n);
            }
            if self.st.numbering_new {
                add_override(&mut self.pkg, &name, CT_NUMBERING)?;
            }
        }
        self.pkg.to_bytes()
    }

    fn part_of(&self, kind: &str) -> Option<String> {
        parse_rels(&self.st.rels)
            .into_iter()
            .find(|r| kind_is(&r.kind, kind) && !r.external)
            .map(|r| resolve(&self.main, &r.target))
    }

    /// Parts that differ from the file as opened (names), after a `save`.
    pub fn changed_parts(&self) -> Vec<String> {
        self.pkg.changed_parts()
    }

    pub fn text_of_block(&mut self, i: usize) -> Option<String> {
        let (d, _) = self.view().ok()?;
        match d.blocks.get(i)? {
            Block::Paragraph { runs, .. } | Block::Heading { runs, .. } => Some(runs_text(runs)),
            _ => None,
        }
    }
}

fn ppr_mut(p: &mut Elem) -> &mut Elem {
    let idx = match p
        .children
        .iter()
        .position(|n| matches!(n, Node::Elem(c) if c.is("pPr")))
    {
        Some(i) => i,
        None => {
            let mut e = Elem::new(&wname(p, "pPr"));
            e.self_closed = false;
            p.children.insert(0, Node::Elem(e));
            0
        }
    };
    match &mut p.children[idx] {
        Node::Elem(e) => e,
        _ => unreachable!("an element was just found or inserted"),
    }
}

fn rename_prefix(e: &mut Elem, from: &str, to: &str) {
    let fix = |n: &str| -> String {
        match n.split_once(':') {
            Some((p, l)) if p == from => {
                if to.is_empty() {
                    l.to_string()
                } else {
                    format!("{to}:{l}")
                }
            }
            _ => n.to_string(),
        }
    };
    e.name = fix(&e.name);
    for a in &mut e.attrs {
        if !a.0.starts_with("xmlns") {
            a.0 = fix(&a.0);
        }
    }
    for c in &mut e.children {
        if let Node::Elem(ch) = c {
            rename_prefix(ch, from, to);
        }
    }
}
