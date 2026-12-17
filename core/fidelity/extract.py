#!/usr/bin/env python3
"""Fidelity helpers. Standard library only.

  extract.py ooxml <file>                      counts and text of a docx, xlsx or pptx, as JSON
  extract.py source <file>                     the same for a .pikkodoc/.pikkosheet/.pikkoslides
  extract.py shape <file>                      the file is a zip with a docx, xlsx or pptx main part
  extract.py compare <manifest> <id> <file>    O3: counts equal expect and the text hash matches
  extract.py fonts <file>                      O4: every font named is on the allowed list
  extract.py probes <manifest> <id> <txt>      P3: every probe is in the pdftotext output
  extract.py pdffonts <pdffonts-output>        P2: every font embedded and in an allowed family
  extract.py pdfinfo <pdfinfo-output> <manifest> <id> <kind>   P1: not encrypted, pages in range
  extract.py pdfimages <pdfimages-output> <manifest> <id>      P4: image count

Text rule (mirrors core/fidelity/gen): lines are headings, paragraphs, list items and table
cells (documents); text cells, not numbers or formulas (workbooks); title, body, right
column and notes per slide, sorted within the slide (decks). Each line has its white space
collapsed; empty lines are dropped; lines are joined with newlines and hashed (sha256).
"""
import hashlib
import json
import re
import sys
import zipfile
import xml.etree.ElementTree as ET

ALLOWED_FONTS = {"Calibri", "Cambria", "Arial", "Times New Roman", "Courier New", "Nirmala UI"}
PDF_FAMILIES = ("Carlito", "Caladea", "Liberation", "NotoSans", "NotoSerif", "Lohit")

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
A = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
P = "{http://schemas.openxmlformats.org/presentationml/2006/main}"
S = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"
R = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}"
PKG = "{http://schemas.openxmlformats.org/package/2006/relationships}"


def norm(s):
    return " ".join(s.split())


def finish(counts, lines):
    lines = [norm(x) for x in lines]
    lines = [x for x in lines if x]
    counts = dict(counts)
    counts["text_sha256"] = hashlib.sha256("\n".join(lines).encode("utf-8")).hexdigest()
    counts["lines"] = lines
    return counts


def empty():
    return dict(headings=0, list_items=0, tables=0, images=0, charts=0, slides=0)


def num_key(name):
    m = re.search(r"(\d+)\.xml$", name)
    return int(m.group(1)) if m else 0


def para_text(p, ns):
    return "".join(t.text or "" for t in p.iter(ns + "t"))


# ---------- docx ----------
def docx(z):
    c = empty()
    root = ET.fromstring(z.read("word/document.xml"))
    body = root.find(W + "body")
    lines = []
    for p in body.iter(W + "p"):
        ppr = p.find(W + "pPr")
        if ppr is not None:
            st = ppr.find(W + "pStyle")
            if st is not None and re.match(r"(?i)heading ?[1-9]$", st.get(W + "val", "")):
                c["headings"] += 1
            elif ppr.find(W + "numPr") is not None:
                c["list_items"] += 1
        lines.append(para_text(p, W))
    c["tables"] = len(list(body.iter(W + "tbl")))
    c["images"] = sum(1 for _ in root.iter(A + "blip"))
    return finish(c, lines)


# ---------- xlsx ----------
def xlsx(z):
    c = empty()
    names = z.namelist()
    shared = []
    if "xl/sharedStrings.xml" in names:
        sst = ET.fromstring(z.read("xl/sharedStrings.xml"))
        for si in sst.findall(S + "si"):
            shared.append("".join(t.text or "" for t in si.iter(S + "t")))
    wb = ET.fromstring(z.read("xl/workbook.xml"))
    rels = ET.fromstring(z.read("xl/_rels/workbook.xml.rels"))
    target = {r.get("Id"): r.get("Target") for r in rels.findall(PKG + "Relationship")}
    lines = []
    for sh in wb.find(S + "sheets").findall(S + "sheet"):
        t = target[sh.get(R + "id")]
        path = t[1:] if t.startswith("/") else "xl/" + t
        sheet = ET.fromstring(z.read(path))

        def key(cell):
            ref = cell.get("r", "A1")
            col = 0
            for ch in re.match(r"[A-Z]+", ref).group(0):
                col = col * 26 + ord(ch) - 64
            return col

        for row in sheet.iter(S + "row"):
            for cell in sorted(row.findall(S + "c"), key=key):
                if cell.find(S + "f") is not None:
                    continue
                kind = cell.get("t")
                if kind == "s":
                    v = cell.find(S + "v")
                    if v is not None:
                        lines.append(shared[int(v.text)])
                elif kind == "inlineStr":
                    lines.append("".join(t.text or "" for t in cell.iter(S + "t")))
    c["charts"] = len([n for n in names if re.match(r"xl/charts/chart\d+\.xml$", n)])
    return finish(c, lines)


# ---------- pptx ----------
def pptx(z):
    c = empty()
    names = z.namelist()
    slides = sorted([n for n in names if re.match(r"ppt/slides/slide\d+\.xml$", n)], key=num_key)
    c["slides"] = len(slides)
    lines = []
    for n in slides:
        root = ET.fromstring(z.read(n))
        c["images"] += sum(1 for _ in root.iter(P + "pic"))
        per = [para_text(p, A) for p in root.iter(A + "p")]
        rel = "ppt/slides/_rels/" + n.split("/")[-1] + ".rels"
        if rel in names:
            for r in ET.fromstring(z.read(rel)).findall(PKG + "Relationship"):
                if r.get("Type", "").endswith("/notesSlide"):
                    nroot = ET.fromstring(z.read("ppt/notesSlides/" + r.get("Target").split("/")[-1]))
                    for sp in nroot.iter(P + "sp"):
                        ph = sp.find(".//" + P + "ph")
                        if ph is not None and ph.get("type") == "body":
                            per.extend(para_text(p, A) for p in sp.iter(A + "p"))
        per = [norm(x) for x in per]
        lines.extend(sorted(x for x in per if x))
    return finish(c, lines)


def ooxml(path):
    with zipfile.ZipFile(path) as z:
        names = z.namelist()
        if "word/document.xml" in names:
            return docx(z)
        if "xl/workbook.xml" in names:
            return xlsx(z)
        if "ppt/presentation.xml" in names:
            return pptx(z)
    raise SystemExit("not a docx, xlsx or pptx")


# ---------- the internal format (self-test of the manifest) ----------
def runs(rs):
    return "".join(r["text"] for r in rs)


def is_number(s):
    return re.fullmatch(r"-?\d+(\.\d+)?", s) is not None


def source(path):
    with zipfile.ZipFile(path) as z:
        b = json.loads(z.read("body.json"))
    c = empty()
    lines = []
    if "blocks" in b:
        for blk in b["blocks"]:
            t = blk["type"]
            if t == "heading":
                c["headings"] += 1
                lines.append(runs(blk["runs"]))
            elif t == "paragraph":
                lines.append(runs(blk["runs"]))
            elif t == "list":
                c["list_items"] += len(blk["items"])
                lines.extend(runs(i) for i in blk["items"])
            elif t == "table":
                c["tables"] += 1
                for row in blk["rows"]:
                    lines.extend(runs(cell) for cell in row)
            elif t == "image":
                c["images"] += 1
    elif "sheets" in b:
        for sh in b["sheets"]:
            c["charts"] += len(sh["charts"])
            for cell in sorted(sh["cells"], key=lambda x: (x["row"], x["col"])):
                i = cell["input"]
                if not i.startswith("=") and not is_number(i):
                    lines.append(i)
    else:
        c["slides"] = len(b["slides"])
        for s in b["slides"]:
            per = [runs(s["title"])] + [runs(p) for p in s["body"]] + [runs(p) for p in s["right"]] + [s["notes"]]
            per = [norm(x) for x in per]
            lines.extend(sorted(x for x in per if x))
            if s.get("image"):
                c["images"] += 1
    return finish(c, lines)


# ---------- checks ----------
def load_expect(manifest, sid):
    for e in json.load(open(manifest, encoding="utf-8")):
        if e["id"] == sid:
            return e["expect"]
    raise SystemExit("no such sample: " + sid)


def compare(manifest, sid, path):
    exp = load_expect(manifest, sid)
    got = ooxml(path)
    bad = [f"{k}: expected {exp[k]}, found {got[k]}" for k in ("headings", "list_items", "tables", "images", "charts", "slides") if exp[k] != got[k]]
    if exp["text_sha256"] != got["text_sha256"]:
        bad.append("the text differs from the source")
    for b in bad:
        print("  " + b)
    return 1 if bad else 0


def shape(path):
    """The main part of a docx, xlsx or pptx, or None when the file is not one."""
    try:
        with zipfile.ZipFile(path) as z:
            names = z.namelist()
    except (zipfile.BadZipFile, OSError):
        return None
    for main in ("word/document.xml", "xl/workbook.xml", "ppt/presentation.xml"):
        if main in names and "[Content_Types].xml" in names:
            return main
    return None


def fonts(path):
    if shape(path) is None:
        print("  not a docx, xlsx or pptx")
        return 1
    found = set()
    with zipfile.ZipFile(path) as z:
        for n in z.namelist():
            if not n.endswith(".xml"):
                continue
            if not n.startswith(("word/", "xl/", "ppt/")):
                continue
            try:
                root = ET.fromstring(z.read(n))
            except ET.ParseError:
                continue
            for el in root.iter():
                tag = el.tag
                if tag == W + "rFonts":
                    for a in ("ascii", "hAnsi", "cs", "eastAsia"):
                        v = el.get(W + a)
                        if v:
                            found.add(v)
                elif tag == W + "font" and el.get(W + "name"):
                    found.add(el.get(W + "name"))
                elif tag in (A + "latin", A + "ea", A + "cs"):
                    v = el.get("typeface")
                    if v and not v.startswith("+"):
                        found.add(v)
                elif tag == S + "name" and el.get("val") and n.endswith("styles.xml"):
                    found.add(el.get("val"))
    bad = sorted(f for f in found if f not in ALLOWED_FONTS)
    for f in bad:
        print("  font not allowed: " + f)
    return 1 if bad else 0


def cluster_norm(s):
    """Drops a space that follows a combining mark. pdftotext puts one inside some
    Indic clusters ("कृपया" comes out as "कृ पया") although the PDF shows one word;
    done to both sides, so only those spaces stop counting."""
    import unicodedata
    out = []
    for i, ch in enumerate(s):
        if ch == " " and i and unicodedata.category(s[i - 1]) in ("Mn", "Mc"):
            continue
        out.append(ch)
    return "".join(out)


def probes(manifest, sid, txt):
    exp = load_expect(manifest, sid)
    text = open(txt, encoding="utf-8", errors="replace").read()
    bad = []
    if "�" in text:
        bad.append("the text has the replacement character U+FFFD")
    flat = cluster_norm(norm(text))
    for p in exp["text_probes"]:
        if cluster_norm(norm(p)) not in flat:
            bad.append("missing: " + p)
    for b in bad:
        print("  " + b)
    return 1 if bad else 0


def pdffonts(path):
    lines = open(path, encoding="utf-8", errors="replace").read().splitlines()[2:]
    rx = re.compile(r"^(\S+)\s+(.+?)\s+(\S+)\s+(yes|no)\s+(yes|no)\s+(yes|no)\s+\d+\s+\d+\s*$")
    rows = [l for l in lines if l.strip()]
    bad = []
    if not rows:
        bad.append("the PDF names no fonts")
    for l in rows:
        m = rx.match(l)
        if not m:
            bad.append("cannot read: " + l)
            continue
        name = re.sub(r"^[A-Z]{6}\+", "", m.group(1))
        if m.group(4) != "yes":
            bad.append(f"not embedded: {name}")
        if not name.startswith(PDF_FAMILIES):
            bad.append(f"font family not allowed: {name}")
    for b in bad:
        print("  " + b)
    return 1 if bad else 0


def pdfinfo(path, manifest, sid, kind):
    exp = load_expect(manifest, sid)
    info = dict(l.split(":", 1) for l in open(path, encoding="utf-8", errors="replace").read().splitlines() if ":" in l)
    bad = []
    if info.get("Encrypted", "").strip().lower().startswith("yes"):
        bad.append("the PDF is encrypted")
    try:
        pages = int(info.get("Pages", "x").strip())
    except ValueError:
        pages = -1
        bad.append("no page count")
    if pages != -1 and not exp["pages_min"] <= pages <= exp["pages_max"]:
        bad.append(f"pages {pages} outside {exp['pages_min']}..{exp['pages_max']}")
    if kind == "deck" and pages != exp["slides"]:
        bad.append(f"pages {pages} but the deck has {exp['slides']} slides")
    for b in bad:
        print("  " + b)
    return 1 if bad else 0


def pdfimages(path, manifest, sid):
    exp = load_expect(manifest, sid)
    rows = [l for l in open(path, encoding="utf-8", errors="replace").read().splitlines()[2:] if l.strip()]
    if len(rows) != exp["images"]:
        print(f"  images: expected {exp['images']}, found {len(rows)}")
        return 1
    return 0


def main(a):
    cmd = a[0] if a else ""
    if cmd in ("ooxml", "source") and len(a) == 2:
        out = (ooxml if cmd == "ooxml" else source)(a[1])
        print(json.dumps(out, ensure_ascii=False, indent=1))
        return 0
    if cmd == "shape" and len(a) == 2:
        if shape(a[1]) is None:
            print("  not a docx, xlsx or pptx")
            return 1
        return 0
    if cmd == "compare" and len(a) == 4:
        return compare(a[1], a[2], a[3])
    if cmd == "fonts" and len(a) == 2:
        return fonts(a[1])
    if cmd == "probes" and len(a) == 4:
        return probes(a[1], a[2], a[3])
    if cmd == "pdffonts" and len(a) == 2:
        return pdffonts(a[1])
    if cmd == "pdfinfo" and len(a) == 5:
        return pdfinfo(a[1], a[2], a[3], a[4])
    if cmd == "pdfimages" and len(a) == 4:
        return pdfimages(a[1], a[2], a[3])
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
