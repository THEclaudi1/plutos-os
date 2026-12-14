//! The zip package. Every part not changed is copied through compressed, as it was, so it
//! survives a save byte for byte. Only parts that were set, added or removed are written new.

use crate::dom::{Elem, Node, Xml};
use crate::{OoxmlError, ReadOnlyReason};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

pub const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 10_000;
pub const MAX_PART_BYTES: usize = 48 * 1024 * 1024;
pub const MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
/// A part that unpacks to more than this many times its packed size, and is over 1 MB, is refused.
const MAX_RATIO: u64 = 250;

const OLE_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

pub struct Package {
    zip: zip::ZipArchive<Cursor<Arc<[u8]>>>,
    orig: Arc<[u8]>,
    names: Vec<String>,
    changed: BTreeMap<String, Vec<u8>>,
    removed: BTreeSet<String>,
    added: Vec<String>,
}

fn is_ole_encrypted(bytes: &[u8]) -> bool {
    // "EncryptedPackage" in UTF-16LE is the stream name of a password-protected OOXML file.
    let needle: Vec<u8> = "EncryptedPackage"
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    bytes.windows(needle.len()).any(|w| w == needle.as_slice())
}

impl Package {
    pub fn open(bytes: &[u8]) -> Result<Package, OoxmlError> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(OoxmlError::TooBig("the file is over 64 MB"));
        }
        if bytes.starts_with(&OLE_MAGIC) {
            return if is_ole_encrypted(bytes) {
                Err(OoxmlError::Encrypted)
            } else {
                Err(OoxmlError::Unsupported(
                    "This is an old Office file (.doc or .xls). Save it as .docx or .xlsx first."
                        .into(),
                ))
            };
        }
        let orig: Arc<[u8]> = Arc::from(bytes);
        let mut zip = zip::ZipArchive::new(Cursor::new(orig.clone()))
            .map_err(|_| OoxmlError::Malformed("it is not an Office file (not a zip)".into()))?;
        if zip.len() > MAX_ENTRIES {
            return Err(OoxmlError::TooBig("it holds too many parts"));
        }
        let mut names = Vec::with_capacity(zip.len());
        let mut seen = BTreeSet::new();
        let mut total = 0u64;
        for i in 0..zip.len() {
            let f = zip
                .by_index_raw(i)
                .map_err(|_| OoxmlError::Malformed("a part of the file cannot be read".into()))?;
            let name = f.name().to_string();
            if name.starts_with('/')
                || name.contains('\\')
                || name.split('/').any(|p| p == "..")
                || name.contains('\0')
            {
                return Err(OoxmlError::Refused(
                    "a part inside it has an unsafe path".into(),
                ));
            }
            if !seen.insert(name.clone()) {
                return Err(OoxmlError::Refused("it holds the same part twice".into()));
            }
            total = total.saturating_add(f.size());
            if total > MAX_TOTAL_BYTES {
                return Err(OoxmlError::TooBig("it unpacks to over 512 MB"));
            }
            let packed = f.compressed_size().max(1);
            if f.size() > 1024 * 1024 && f.size() / packed > MAX_RATIO {
                return Err(OoxmlError::TooBig(
                    "a part unpacks to far more than it holds (a zip bomb)",
                ));
            }
            names.push(name);
        }
        Ok(Package {
            zip,
            orig,
            names,
            changed: BTreeMap::new(),
            removed: BTreeSet::new(),
            added: Vec::new(),
        })
    }

    pub fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .names
            .iter()
            .filter(|n| !self.removed.contains(*n))
            .cloned()
            .collect();
        v.extend(self.added.iter().cloned());
        v
    }

    pub fn has(&self, name: &str) -> bool {
        if self.removed.contains(name) {
            return false;
        }
        self.changed.contains_key(name) || self.names.iter().any(|n| n == name)
    }

    pub fn is_changed(&self) -> bool {
        !self.changed.is_empty() || !self.removed.is_empty()
    }

    pub fn changed_parts(&self) -> Vec<String> {
        let mut v: Vec<String> = self.changed.keys().cloned().collect();
        v.extend(self.removed.iter().cloned());
        v
    }

    pub fn read(&mut self, name: &str) -> Result<Vec<u8>, OoxmlError> {
        self.read_capped(name, MAX_PART_BYTES)
    }

    pub fn read_capped(&mut self, name: &str, cap: usize) -> Result<Vec<u8>, OoxmlError> {
        if self.removed.contains(name) {
            return Err(OoxmlError::Malformed(format!("{name} is missing")));
        }
        if let Some(b) = self.changed.get(name) {
            return Ok(b.clone());
        }
        let f = self
            .zip
            .by_name(name)
            .map_err(|_| OoxmlError::Malformed(format!("{name} is missing")))?;
        if f.size() > cap as u64 {
            return Err(OoxmlError::TooBig("a part is too big"));
        }
        let mut out = Vec::new();
        f.take(cap as u64 + 1)
            .read_to_end(&mut out)
            .map_err(|_| OoxmlError::Malformed(format!("{name} cannot be read")))?;
        if out.len() > cap {
            return Err(OoxmlError::TooBig("a part is too big"));
        }
        Ok(out)
    }

    pub fn read_xml(&mut self, name: &str) -> Result<Xml, OoxmlError> {
        let b = self.read(name)?;
        Xml::parse(&b)
    }

    pub fn read_xml_opt(&mut self, name: &str) -> Result<Option<Xml>, OoxmlError> {
        if self.has(name) {
            Ok(Some(self.read_xml(name)?))
        } else {
            Ok(None)
        }
    }

    pub fn set(&mut self, name: &str, bytes: Vec<u8>) {
        if self.removed.remove(name) {
            // A part that was removed and is set again goes back in its place.
        }
        if !self.names.iter().any(|n| n == name) && !self.added.iter().any(|n| n == name) {
            self.added.push(name.to_string());
        }
        self.changed.insert(name.to_string(), bytes);
    }

    pub fn set_xml(&mut self, name: &str, xml: &Xml) {
        self.set(name, xml.to_bytes());
    }

    pub fn remove(&mut self, name: &str) {
        self.changed.remove(name);
        self.added.retain(|n| n != name);
        if self.names.iter().any(|n| n == name) {
            self.removed.insert(name.to_string());
        }
    }

    /// The package as a zip. With nothing changed this is the original file, byte for byte.
    pub fn to_bytes(&mut self) -> Result<Vec<u8>, OoxmlError> {
        if !self.is_changed() {
            return Ok(self.orig.to_vec());
        }
        let werr = |_| OoxmlError::Malformed("the file cannot be written".into());
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..self.names.len() {
            let name = self.names[i].clone();
            if self.removed.contains(&name) {
                continue;
            }
            if let Some(data) = self.changed.get(&name) {
                let mut opts = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated);
                if let Ok(f) = self.zip.by_index_raw(i) {
                    if let Some(t) = f.last_modified() {
                        opts = opts.last_modified_time(t);
                    }
                }
                w.start_file(name, opts).map_err(werr)?;
                w.write_all(data)
                    .map_err(|_| OoxmlError::Malformed("the file cannot be written".into()))?;
            } else {
                let f = self.zip.by_index_raw(i).map_err(|_| {
                    OoxmlError::Malformed("a part of the file cannot be read".into())
                })?;
                w.raw_copy_file(f).map_err(werr)?;
            }
        }
        for name in &self.added {
            let data = &self.changed[name];
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            w.start_file(name.clone(), opts).map_err(werr)?;
            w.write_all(data)
                .map_err(|_| OoxmlError::Malformed("the file cannot be written".into()))?;
        }
        let out = w.finish().map_err(werr)?.into_inner();
        if out.len() > MAX_FILE_BYTES {
            return Err(OoxmlError::TooBig("the saved file would be over 64 MB"));
        }
        Ok(out)
    }

    /// Macro-enabled, template and encrypted-looking packages are read only.
    pub fn read_only_reason(&mut self) -> Result<Option<ReadOnlyReason>, OoxmlError> {
        if self
            .names
            .iter()
            .any(|n| n.to_ascii_lowercase().ends_with("vbaproject.bin"))
        {
            return Ok(Some(ReadOnlyReason::Macros));
        }
        let ct = self.read_xml("[Content_Types].xml")?;
        if let Some(root) = ct.root() {
            for e in root.elems() {
                let t = e
                    .attr("ContentType")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if t.contains("macroenabled") || t.contains("vbaproject") {
                    return Ok(Some(ReadOnlyReason::Macros));
                }
                if t.ends_with(".template.main+xml") {
                    return Ok(Some(ReadOnlyReason::Template));
                }
            }
        }
        Ok(None)
    }
}

// ---------------------------------------------------------------- relationships

#[derive(Debug, Clone)]
pub struct Rel {
    pub id: String,
    pub kind: String,
    pub target: String,
    pub external: bool,
}

pub fn rels_name(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

pub fn parse_rels(x: &Xml) -> Vec<Rel> {
    let mut v = Vec::new();
    if let Some(r) = x.root() {
        for e in r.elems().filter(|e| e.is("Relationship")) {
            v.push(Rel {
                id: e.attr("Id").unwrap_or_default(),
                kind: e.attr("Type").unwrap_or_default(),
                target: e.attr("Target").unwrap_or_default(),
                external: e.attr("TargetMode").as_deref() == Some("External"),
            });
        }
    }
    v
}

/// Resolve a relationship target against the part that holds the relationship.
pub fn resolve(base_part: &str, target: &str) -> String {
    if let Some(t) = target.strip_prefix('/') {
        return t.to_string();
    }
    let mut parts: Vec<&str> = base_part.split('/').collect();
    parts.pop();
    for seg in target.split('/') {
        match seg {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

pub fn kind_is(kind: &str, suffix: &str) -> bool {
    kind.rsplit('/').next() == Some(suffix)
}

pub fn next_rel_id(rels: &Xml) -> String {
    let mut n = 1u32;
    if let Some(r) = rels.root() {
        for e in r.elems() {
            if let Some(id) = e.attr("Id")
                && let Some(d) = id.strip_prefix("rId")
                && let Ok(k) = d.parse::<u32>()
            {
                n = n.max(k + 1);
            }
        }
    }
    format!("rId{n}")
}

/// Add a relationship to a rels part (created if the package has none); returns the new id.
pub fn add_rel(
    pkg: &mut Package,
    part: &str,
    kind: &str,
    target: &str,
    external: bool,
) -> Result<String, OoxmlError> {
    let name = rels_name(part);
    let mut x = match pkg.read_xml_opt(&name)? {
        Some(x) => x,
        None => Xml::parse(
            b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>",
        )?,
    };
    let id = next_rel_id(&x);
    let mut e = Elem::new("Relationship")
        .with_attr("Id", &id)
        .with_attr("Type", kind)
        .with_attr("Target", target);
    if external {
        e = e.with_attr("TargetMode", "External");
    }
    let root = x
        .root_mut()
        .ok_or_else(|| OoxmlError::Malformed("a relationships part has no root".into()))?;
    root.children.push(Node::Elem(e));
    pkg.set_xml(&name, &x);
    Ok(id)
}

/// Make sure `[Content_Types].xml` has an Override for a part.
pub fn add_override(pkg: &mut Package, part: &str, content_type: &str) -> Result<(), OoxmlError> {
    let mut x = pkg.read_xml("[Content_Types].xml")?;
    let root = x
        .root_mut()
        .ok_or_else(|| OoxmlError::Malformed("[Content_Types].xml has no root".into()))?;
    let pn = format!("/{part}");
    if root
        .elems()
        .any(|e| e.is("Override") && e.attr("PartName").as_deref() == Some(pn.as_str()))
    {
        return Ok(());
    }
    root.children.push(Node::Elem(
        Elem::new("Override")
            .with_attr("PartName", &pn)
            .with_attr("ContentType", content_type),
    ));
    pkg.set_xml("[Content_Types].xml", &x);
    Ok(())
}

/// The main part of the package (`officeDocument` relationship in `_rels/.rels`).
pub fn main_part(pkg: &mut Package) -> Result<String, OoxmlError> {
    let rels = pkg
        .read_xml_opt("_rels/.rels")?
        .ok_or_else(|| OoxmlError::Malformed("it has no package relationships".into()))?;
    let rels = parse_rels(&rels);
    let r = rels
        .iter()
        .find(|r| kind_is(&r.kind, "officeDocument") && !r.external)
        .ok_or_else(|| OoxmlError::Malformed("it has no main document".into()))?;
    let name = resolve("x", &r.target);
    if !pkg.has(&name) {
        return Err(OoxmlError::Malformed("its main document is missing".into()));
    }
    Ok(name)
}
