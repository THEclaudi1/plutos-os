//! A small XML tree that keeps everything it reads: element and attribute names exactly as written
//! (prefixes and `xmlns` declarations included), attribute values and text as the escaped source
//! text, comments, processing instructions, CDATA and the prolog. Writing a tree that was not
//! changed gives the same XML back (inside a tag, quotes become `"` and runs of spaces become one).

use crate::OoxmlError;
use quick_xml::Reader;
use quick_xml::events::Event;

pub const MAX_DEPTH: usize = 200;
const MAX_NODES: usize = 2_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Elem(Elem),
    /// Character data as the source wrote it (still escaped).
    Text(String),
    /// A comment, CDATA section, processing instruction, declaration or doctype, verbatim.
    Raw(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Elem {
    pub name: String,
    /// Attribute values are the escaped source text.
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
    pub self_closed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Xml {
    pub bom: bool,
    /// Everything before and after the root element, and the root itself.
    pub nodes: Vec<Node>,
}

pub fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, l)| l)
}

pub fn prefix(name: &str) -> &str {
    name.split_once(':').map_or("", |(p, _)| p)
}

pub fn escape_text(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '\r' => o.push_str("&#13;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => o.push(c),
        }
    }
    o
}

pub fn escape_attr(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\n' => o.push_str("&#10;"),
            '\r' => o.push_str("&#13;"),
            '\t' => o.push_str("&#9;"),
            c if (c as u32) < 0x20 => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => o.push(c),
        }
    }
    o
}

pub fn unescape(raw: &str) -> String {
    quick_xml::escape::unescape(raw)
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| raw.to_string())
}

impl Elem {
    pub fn new(name: &str) -> Elem {
        Elem {
            name: name.to_string(),
            attrs: Vec::new(),
            children: Vec::new(),
            self_closed: true,
        }
    }

    pub fn with_attr(mut self, key: &str, value: &str) -> Elem {
        self.attrs.push((key.to_string(), escape_attr(value)));
        self
    }

    pub fn with_child(mut self, e: Elem) -> Elem {
        self.children.push(Node::Elem(e));
        self
    }

    pub fn with_text(mut self, t: &str) -> Elem {
        self.children.push(Node::Text(escape_text(t)));
        self
    }

    pub fn local(&self) -> &str {
        local(&self.name)
    }

    pub fn is(&self, l: &str) -> bool {
        self.local() == l
    }

    /// An attribute by local name (`val` finds `w:val`). Namespace declarations are skipped.
    pub fn attr(&self, l: &str) -> Option<String> {
        self.attrs
            .iter()
            .find(|(k, _)| !k.starts_with("xmlns") && local(k) == l)
            .map(|(_, v)| unescape(v))
    }

    /// An attribute by its full name (`r:id`).
    pub fn attr_full(&self, k: &str) -> Option<String> {
        self.attrs
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| unescape(v))
    }

    pub fn set_attr(&mut self, l: &str, pfx: &str, value: &str) {
        let esc = escape_attr(value);
        if let Some(a) = self
            .attrs
            .iter_mut()
            .find(|(k, _)| !k.starts_with("xmlns") && local(k) == l)
        {
            a.1 = esc;
        } else {
            let key = if pfx.is_empty() {
                l.to_string()
            } else {
                format!("{pfx}:{l}")
            };
            self.attrs.push((key, esc));
        }
    }

    pub fn remove_attr(&mut self, l: &str) {
        self.attrs
            .retain(|(k, _)| k.starts_with("xmlns") || local(k) != l);
    }

    pub fn elems(&self) -> impl Iterator<Item = &Elem> {
        self.children.iter().filter_map(|n| match n {
            Node::Elem(e) => Some(e),
            _ => None,
        })
    }

    pub fn elems_mut(&mut self) -> impl Iterator<Item = &mut Elem> {
        self.children.iter_mut().filter_map(|n| match n {
            Node::Elem(e) => Some(e),
            _ => None,
        })
    }

    pub fn child(&self, l: &str) -> Option<&Elem> {
        self.elems().find(|e| e.is(l))
    }

    pub fn child_mut(&mut self, l: &str) -> Option<&mut Elem> {
        self.elems_mut().find(|e| e.is(l))
    }

    pub fn child_index(&self, l: &str) -> Option<usize> {
        self.children
            .iter()
            .position(|n| matches!(n, Node::Elem(e) if e.is(l)))
    }

    /// Unescaped text directly inside this element.
    pub fn own_text(&self) -> String {
        let mut s = String::new();
        for n in &self.children {
            if let Node::Text(t) = n {
                s.push_str(&unescape(t));
            }
        }
        s
    }

    /// All text below this element, in order.
    pub fn deep_text(&self) -> String {
        let mut s = String::new();
        fn walk(e: &Elem, s: &mut String) {
            for n in &e.children {
                match n {
                    Node::Text(t) => s.push_str(&unescape(t)),
                    Node::Elem(c) => walk(c, s),
                    Node::Raw(_) => {}
                }
            }
        }
        walk(self, &mut s);
        s
    }

    fn write(&self, out: &mut String) {
        out.push('<');
        out.push_str(&self.name);
        for (k, v) in &self.attrs {
            out.push(' ');
            out.push_str(k);
            out.push_str("=\"");
            if v.contains('"') {
                out.push_str(&v.replace('"', "&quot;"));
            } else {
                out.push_str(v);
            }
            out.push('"');
        }
        if self.children.is_empty() && self.self_closed {
            out.push_str("/>");
            return;
        }
        out.push('>');
        for c in &self.children {
            write_node(c, out);
        }
        out.push_str("</");
        out.push_str(&self.name);
        out.push('>');
    }
}

fn write_node(n: &Node, out: &mut String) {
    match n {
        Node::Elem(e) => e.write(out),
        Node::Text(t) | Node::Raw(t) => out.push_str(t),
    }
}

impl Xml {
    pub fn root(&self) -> Option<&Elem> {
        self.nodes.iter().find_map(|n| match n {
            Node::Elem(e) => Some(e),
            _ => None,
        })
    }

    pub fn root_mut(&mut self) -> Option<&mut Elem> {
        self.nodes.iter_mut().find_map(|n| match n {
            Node::Elem(e) => Some(e),
            _ => None,
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut s = String::new();
        for n in &self.nodes {
            write_node(n, &mut s);
        }
        let mut out = Vec::with_capacity(s.len() + 3);
        if self.bom {
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
        }
        out.extend_from_slice(s.as_bytes());
        out
    }

    pub fn parse(bytes: &[u8]) -> Result<Xml, OoxmlError> {
        let bad = |why: &str| OoxmlError::Malformed(format!("a part holds damaged XML ({why})"));
        let (bom, body) = match bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
            Some(rest) => (true, rest),
            None => (false, bytes),
        };
        if body.starts_with(&[0xFF, 0xFE]) || body.starts_with(&[0xFE, 0xFF]) {
            return Err(bad("it is not UTF-8"));
        }
        let src = std::str::from_utf8(body).map_err(|_| bad("it is not UTF-8"))?;
        let mut reader = Reader::from_str(src);
        let mut prev: usize = 0;
        let mut top: Vec<Node> = Vec::new();
        let mut stack: Vec<Elem> = Vec::new();
        let mut count = 0usize;
        let mut root_seen = false;

        fn push(top: &mut Vec<Node>, stack: &mut [Elem], n: Node) {
            match stack.last_mut() {
                Some(p) => p.children.push(n),
                None => top.push(n),
            }
        }
        fn add_text(top: &mut Vec<Node>, stack: &mut [Elem], t: &str) {
            let list = match stack.last_mut() {
                Some(p) => &mut p.children,
                None => top,
            };
            if let Some(Node::Text(prev)) = list.last_mut() {
                prev.push_str(t);
            } else {
                list.push(Node::Text(t.to_string()));
            }
        }
        fn open(e: &quick_xml::events::BytesStart, self_closed: bool) -> Result<Elem, String> {
            let name = std::str::from_utf8(e.name().as_ref())
                .map_err(|_| "a name is not UTF-8".to_string())?
                .to_string();
            let mut attrs = Vec::new();
            for a in e.attributes() {
                let a = a.map_err(|_| "an attribute is damaged".to_string())?;
                let k = std::str::from_utf8(a.key.as_ref())
                    .map_err(|_| "a name is not UTF-8".to_string())?
                    .to_string();
                let v = std::str::from_utf8(&a.value)
                    .map_err(|_| "a value is not UTF-8".to_string())?
                    .to_string();
                attrs.push((k, v));
            }
            Ok(Elem {
                name,
                attrs,
                children: Vec::new(),
                self_closed,
            })
        }

        loop {
            let ev = reader.read_event().map_err(|e| bad(&e.to_string()))?;
            let end = reader.buffer_position() as usize;
            let raw = src.get(prev..end).ok_or_else(|| bad("a cut inside text"))?;
            prev = end;
            count += 1;
            if count > MAX_NODES {
                return Err(OoxmlError::TooBig("a part holds too many XML nodes"));
            }
            match ev {
                Event::Eof => break,
                Event::Start(e) => {
                    if stack.len() >= MAX_DEPTH {
                        return Err(OoxmlError::TooBig("a part is nested too deeply"));
                    }
                    if stack.is_empty() {
                        if root_seen {
                            return Err(bad("two root elements"));
                        }
                        root_seen = true;
                    }
                    stack.push(open(&e, false).map_err(|w| bad(&w))?);
                }
                Event::Empty(e) => {
                    if stack.is_empty() {
                        if root_seen {
                            return Err(bad("two root elements"));
                        }
                        root_seen = true;
                    }
                    let el = open(&e, true).map_err(|w| bad(&w))?;
                    push(&mut top, &mut stack, Node::Elem(el));
                }
                Event::End(_) => {
                    let done = stack.pop().ok_or_else(|| bad("an unmatched end tag"))?;
                    push(&mut top, &mut stack, Node::Elem(done));
                }
                Event::Text(_) | Event::GeneralRef(_) => add_text(&mut top, &mut stack, raw),
                Event::CData(_) | Event::Comment(_) | Event::PI(_) | Event::Decl(_) => {
                    push(&mut top, &mut stack, Node::Raw(raw.to_string()))
                }
                Event::DocType(_) => {
                    // A doctype can declare entities; none belong in Office files.
                    return Err(OoxmlError::Refused(
                        "a part declares a document type, which Office files never do".into(),
                    ));
                }
            }
        }
        if !stack.is_empty() {
            return Err(bad("an element is not closed"));
        }
        if !root_seen {
            return Err(bad("no root element"));
        }
        Ok(Xml { bom, nodes: top })
    }
}
