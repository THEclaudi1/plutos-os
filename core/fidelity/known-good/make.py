#!/usr/bin/env python3
"""Writes the hand-made known-good docx, xlsx and pptx next to this script, from the text of
corpus samples doc-01, sheet-01 and deck-01. Plain XML written by hand; standard library only.
The matching PDFs are the LibreOffice conversion of these three files (made in the office image
and committed), so they carry embedded Carlito fonts. Run: python3 make.py"""
import json
import os
import zipfile
from xml.sax.saxutils import escape

HERE = os.path.dirname(os.path.abspath(__file__))
CORPUS = os.path.join(HERE, "..", "corpus")
NS_R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
NS_PKG = "http://schemas.openxmlformats.org/package/2006/relationships"
NS_CT = "http://schemas.openxmlformats.org/package/2006/content-types"
HEAD = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'


def body(name):
    with zipfile.ZipFile(os.path.join(CORPUS, name)) as z:
        return json.loads(z.read("body.json"))


def runs(rs):
    return "".join(r["text"] for r in rs)


def write(path, parts):
    with zipfile.ZipFile(os.path.join(HERE, path), "w", zipfile.ZIP_DEFLATED) as z:
        for name, data in parts:
            info = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(info, HEAD + data)


def rels(items):
    return f'<Relationships xmlns="{NS_PKG}">' + "".join(
        f'<Relationship Id="{i}" Type="{t}" Target="{g}"/>' for i, t, g in items
    ) + "</Relationships>"


def ct(defaults, overrides):
    return (
        f'<Types xmlns="{NS_CT}">'
        + "".join(f'<Default Extension="{e}" ContentType="{c}"/>' for e, c in defaults)
        + "".join(f'<Override PartName="{p}" ContentType="{c}"/>' for p, c in overrides)
        + "</Types>"
    )


DEF = [("rels", "application/vnd.openxmlformats-package.relationships+xml"), ("xml", "application/xml")]
OD = NS_R + "/officeDocument"

# ---------------- docx ----------------
W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"


def make_docx():
    d = body("doc-01.pikkodoc")
    paras = ""
    for b in d["blocks"]:
        rpr = '<w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:cs="Calibri"/>'
        bold = any(r.get("bold") for r in b["runs"])
        rpr += ("<w:b/>" if bold else "") + '<w:sz w:val="22"/></w:rPr>'
        paras += f'<w:p><w:r>{rpr}<w:t xml:space="preserve">{escape(runs(b["runs"]))}</w:t></w:r></w:p>'
    doc = (
        f'<w:document xmlns:w="{W}"><w:body>{paras}'
        '<w:sectPr><w:pgSz w:w="12240" w:h="15840"/>'
        '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/>'
        "</w:sectPr></w:body></w:document>"
    )
    styles = (
        f'<w:styles xmlns:w="{W}"><w:docDefaults><w:rPrDefault><w:rPr>'
        '<w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:cs="Calibri"/><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults>'
        '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style></w:styles>'
    )
    write("doc-01.docx", [
        ("[Content_Types].xml", ct(DEF, [
            ("/word/document.xml", "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"),
            ("/word/styles.xml", "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"),
        ])),
        ("_rels/.rels", rels([("rId1", OD, "word/document.xml")])),
        ("word/_rels/document.xml.rels", rels([("rId1", NS_R + "/styles", "styles.xml")])),
        ("word/document.xml", doc),
        ("word/styles.xml", styles),
    ])


# ---------------- xlsx ----------------
S = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"


def col_letter(c):
    return chr(ord("A") + c)


def make_xlsx():
    wb = body("sheet-01.pikkosheet")
    sheet = wb["sheets"][0]
    strings = []

    def sst(t):
        if t not in strings:
            strings.append(t)
        return strings.index(t)

    values = {}
    for c in sheet["cells"]:
        if not c["input"].startswith("="):
            values[(c["row"], c["col"])] = c["input"]
    rows = {}
    for c in sorted(sheet["cells"], key=lambda x: (x["row"], x["col"])):
        ref = f'{col_letter(c["col"])}{c["row"] + 1}'
        style = (1 if c["bold"] else 0) + (2 if c["fmt"] == "Rupee" else 0)
        inp = c["input"]
        if inp.startswith("="):
            total = sum(float(v) for (r, k), v in values.items() if k == 1 and r >= 1 and v.replace(".", "").isdigit())
            cell = f'<c r="{ref}" s="{style}"><f>{escape(inp[1:])}</f><v>{total:g}</v></c>'
        elif inp.replace(".", "").isdigit():
            cell = f'<c r="{ref}" s="{style}"><v>{inp}</v></c>'
        else:
            cell = f'<c r="{ref}" s="{style}" t="s"><v>{sst(inp)}</v></c>'
        rows.setdefault(c["row"], []).append(cell)
    sheetdata = "".join(f'<row r="{r + 1}">{"".join(cs)}</row>' for r, cs in sorted(rows.items()))
    cols = "".join(f'<col min="{i + 1}" max="{i + 1}" width="{w}" customWidth="1"/>' for i, w in enumerate(sheet["col_widths"]))
    ws = f'<worksheet xmlns="{S}" xmlns:r="{NS_R}"><cols>{cols}</cols><sheetData>{sheetdata}</sheetData></worksheet>'
    styles = (
        f'<styleSheet xmlns="{S}"><numFmts count="1"><numFmt numFmtId="164" formatCode="&quot;₹&quot;#,##0.00"/></numFmts>'
        '<fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts>'
        '<fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>'
        '<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>'
        '<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>'
        '<cellXfs count="4">'
        '<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>'
        '<xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/>'
        '<xf numFmtId="164" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/>'
        '<xf numFmtId="164" fontId="1" fillId="0" borderId="0" xfId="0" applyNumberFormat="1" applyFont="1"/>'
        '</cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>'
    )
    sst_xml = f'<sst xmlns="{S}" count="{len(strings)}" uniqueCount="{len(strings)}">' + "".join(
        f'<si><t xml:space="preserve">{escape(t)}</t></si>' for t in strings) + "</sst>"
    write("sheet-01.xlsx", [
        ("[Content_Types].xml", ct(DEF, [
            ("/xl/workbook.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"),
            ("/xl/worksheets/sheet1.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"),
            ("/xl/styles.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"),
            ("/xl/sharedStrings.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"),
        ])),
        ("_rels/.rels", rels([("rId1", OD, "xl/workbook.xml")])),
        ("xl/workbook.xml", f'<workbook xmlns="{S}" xmlns:r="{NS_R}"><sheets><sheet name="{escape(sheet["name"])}" sheetId="1" r:id="rId1"/></sheets></workbook>'),
        ("xl/_rels/workbook.xml.rels", rels([
            ("rId1", NS_R + "/worksheet", "worksheets/sheet1.xml"),
            ("rId2", NS_R + "/styles", "styles.xml"),
            ("rId3", NS_R + "/sharedStrings", "sharedStrings.xml"),
        ])),
        ("xl/worksheets/sheet1.xml", ws),
        ("xl/styles.xml", styles),
        ("xl/sharedStrings.xml", sst_xml),
    ])


# ---------------- pptx ----------------
A = "http://schemas.openxmlformats.org/drawingml/2006/main"
P = "http://schemas.openxmlformats.org/presentationml/2006/main"
NSALL = f'xmlns:a="{A}" xmlns:r="{NS_R}" xmlns:p="{P}"'
GRP = ('<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>'
       '<p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>')


def theme():
    def clr(n, v):
        return f'<a:{n}><a:srgbClr val="{v}"/></a:{n}>'
    colors = "".join([
        clr("dk1", "000000"), clr("lt1", "FFFFFF"), clr("dk2", "0B1520"), clr("lt2", "EAF0F5"),
        clr("accent1", "FF8A66"), clr("accent2", "9FD3FF"), clr("accent3", "FFE2BE"),
        clr("accent4", "4F81BD"), clr("accent5", "8064A2"), clr("accent6", "F79646"),
        clr("hlink", "0000FF"), clr("folHlink", "800080"),
    ])
    fill = '<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>'
    line = '<a:ln w="9525"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln>'
    return (
        f'<a:theme xmlns:a="{A}" name="Pikko known good"><a:themeElements>'
        f'<a:clrScheme name="Pikko">{colors}</a:clrScheme>'
        '<a:fontScheme name="Pikko"><a:majorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont>'
        '<a:minorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont></a:fontScheme>'
        f'<a:fmtScheme name="Pikko"><a:fillStyleLst>{fill}{fill}{fill}</a:fillStyleLst>'
        f'<a:lnStyleLst>{line}{line}{line}</a:lnStyleLst>'
        '<a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst>'
        f'<a:bgFillStyleLst>{fill}{fill}{fill}</a:bgFillStyleLst></a:fmtScheme>'
        "</a:themeElements></a:theme>"
    )


def shape(sid, name, ph, x, y, cx, cy, lines, size):
    paras = "".join(
        f'<a:p><a:r><a:rPr lang="en-US" sz="{size}"><a:latin typeface="Calibri"/></a:rPr><a:t>{escape(t)}</a:t></a:r></a:p>'
        for t in lines
    )
    return (
        f'<p:sp><p:nvSpPr><p:cNvPr id="{sid}" name="{name}"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr>{ph}</p:nvPr></p:nvSpPr>'
        f'<p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm></p:spPr>'
        f'<p:txBody><a:bodyPr/><a:lstStyle/>{paras}</p:txBody></p:sp>'
    )


def make_pptx():
    d = body("deck-01.pikkoslides")
    n = len(d["slides"])
    parts = []
    ctov = [
        ("/ppt/presentation.xml", "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"),
        ("/ppt/slideMasters/slideMaster1.xml", "application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"),
        ("/ppt/slideLayouts/slideLayout1.xml", "application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"),
        ("/ppt/theme/theme1.xml", "application/vnd.openxmlformats-officedocument.theme+xml"),
    ] + [(f"/ppt/slides/slide{i}.xml", "application/vnd.openxmlformats-officedocument.presentationml.slide+xml") for i in range(1, n + 1)]
    parts.append(("[Content_Types].xml", ct(DEF, ctov)))
    parts.append(("_rels/.rels", rels([("rId1", OD, "ppt/presentation.xml")])))
    ids = "".join(f'<p:sldId id="{256 + i}" r:id="rId{i + 2}"/>' for i in range(n))
    parts.append(("ppt/presentation.xml",
        f'<p:presentation {NSALL}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst>'
        f'<p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>'))
    parts.append(("ppt/_rels/presentation.xml.rels", rels(
        [("rId1", NS_R + "/slideMaster", "slideMasters/slideMaster1.xml")]
        + [(f"rId{i + 2}", NS_R + "/slide", f"slides/slide{i + 1}.xml") for i in range(n)]
        + [(f"rId{n + 2}", NS_R + "/theme", "theme/theme1.xml")])))
    parts.append(("ppt/slideMasters/slideMaster1.xml",
        f'<p:sldMaster {NSALL}><p:cSld><p:spTree>{GRP}</p:spTree></p:cSld>'
        '<p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>'
        '<p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst></p:sldMaster>'))
    parts.append(("ppt/slideMasters/_rels/slideMaster1.xml.rels", rels([
        ("rId1", NS_R + "/slideLayout", "../slideLayouts/slideLayout1.xml"),
        ("rId2", NS_R + "/theme", "../theme/theme1.xml")])))
    parts.append(("ppt/slideLayouts/slideLayout1.xml",
        f'<p:sldLayout {NSALL} type="obj"><p:cSld name="Title and content"><p:spTree>{GRP}</p:spTree></p:cSld>'
        "<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"))
    parts.append(("ppt/slideLayouts/_rels/slideLayout1.xml.rels", rels([("rId1", NS_R + "/slideMaster", "../slideMasters/slideMaster1.xml")])))
    parts.append(("ppt/theme/theme1.xml", theme()))
    for i, s in enumerate(d["slides"], 1):
        title = runs(s["title"])
        body_lines = [runs(p) for p in s["body"]]
        if s["layout"] == "Title":
            shapes = shape(2, "Title", '<p:ph type="ctrTitle"/>', 914400, 1900000, 10363200, 1300000, [title], 4400)
            shapes += shape(3, "Subtitle", '<p:ph type="subTitle" idx="1"/>', 914400, 3400000, 10363200, 1000000, body_lines, 2400)
        else:
            shapes = shape(2, "Title", '<p:ph type="title"/>', 914400, 500000, 10363200, 1000000, [title], 3600)
            shapes += shape(3, "Content", '<p:ph type="body" idx="1"/>', 914400, 1800000, 10363200, 4200000, body_lines, 2800)
        parts.append((f"ppt/slides/slide{i}.xml",
            f'<p:sld {NSALL}><p:cSld><p:spTree>{GRP}{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>'))
        parts.append((f"ppt/slides/_rels/slide{i}.xml.rels", rels([("rId1", NS_R + "/slideLayout", "../slideLayouts/slideLayout1.xml")])))
    write("deck-01.pptx", parts)


make_docx()
make_xlsx()
make_pptx()
print("wrote doc-01.docx sheet-01.xlsx deck-01.pptx")
