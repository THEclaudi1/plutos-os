#!/usr/bin/env python3
"""Builds the small Office fixtures the round-trip tests use (python3 make.py).

LibreOffice is not on the runner, so these are hand-written to look like what Word and Excel
write: rsid attributes, mc:AlternateContent, bookmarks, fields, tracked changes, shared formulas,
cached values, a calc chain, a chart, a theme, custom XML, comments, headers and footers.
Output is deterministic (fixed timestamps), so the committed files only change when this does.
"""
import struct, sys, zlib, zipfile, os

OUT = os.path.dirname(os.path.abspath(__file__))
TS = (2026, 12, 13, 9, 0, 0)

def png(w, h, rgb=(200, 30, 30)):
    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    raw = b"".join(b"\x00" + bytes(rgb) * w for _ in range(h))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))

def write(name, parts):
    path = os.path.join(OUT, name)
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for n, data in parts:
            zi = zipfile.ZipInfo(n, TS)
            zi.compress_type = zipfile.ZIP_DEFLATED
            zi.external_attr = 0o600 << 16
            z.writestr(zi, data if isinstance(data, bytes) else data.encode("utf-8"))
    print("wrote", name, os.path.getsize(path))

DECL = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
PR = "http://schemas.openxmlformats.org/package/2006/relationships"
CT = "http://schemas.openxmlformats.org/package/2006/content-types"

def rels(items):
    body = "".join(f'<Relationship Id="{i}" Type="{t}" Target="{g}"{" TargetMode=\"External\"" if ext else ""}/>' for i, t, g, ext in items)
    return f'{DECL}<Relationships xmlns="{PR}">{body}</Relationships>'

def ctypes(defaults, overrides):
    d = "".join(f'<Default Extension="{e}" ContentType="{c}"/>' for e, c in defaults)
    o = "".join(f'<Override PartName="{p}" ContentType="{c}"/>' for p, c in overrides)
    return f'{DECL}<Types xmlns="{CT}">{d}{o}</Types>'

CORE = lambda title: (f'{DECL}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" '
    'xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" '
    'xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">'
    f'<dc:title>{title}</dc:title><dc:creator>Asha Rao</dc:creator><cp:lastModifiedBy>Asha Rao</cp:lastModifiedBy>'
    '<dcterms:created xsi:type="dcterms:W3CDTF">2026-11-02T10:15:00Z</dcterms:created>'
    '<dcterms:modified xsi:type="dcterms:W3CDTF">2026-12-01T18:40:00Z</dcterms:modified></cp:coreProperties>')

THEME = (f'{DECL}<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office Theme"><a:themeElements>'
    '<a:clrScheme name="Office"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1>'
    '<a:dk2><a:srgbClr val="44546A"/></a:dk2><a:lt2><a:srgbClr val="E7E6E6"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1></a:clrScheme>'
    '<a:fontScheme name="Office"><a:majorFont><a:latin typeface="Calibri Light"/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/></a:minorFont></a:fontScheme>'
    '<a:fmtScheme name="Office"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst></a:fmtScheme>'
    '</a:themeElements><a:custClrLst/></a:theme>')

# ------------------------------------------------------------------------------ Word

NSDECL = (f'xmlns:wpc="http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" '
    f'xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:r="{R}" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" '
    'xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
    'xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:w10="urn:schemas-microsoft-com:office:word" '
    f'xmlns:w="{W}" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" '
    'mc:Ignorable="w14"')

def run(text, rpr=""):
    return f'<w:r w:rsidR="00A1B2C3">{"<w:rPr>"+rpr+"</w:rPr>" if rpr else ""}<w:t xml:space="preserve">{text}</w:t></w:r>'

def para(runs, ppr="", rsid="00A1B2C3"):
    return f'<w:p w:rsidR="{rsid}" w:rsidRDefault="{rsid}">{"<w:pPr>"+ppr+"</w:pPr>" if ppr else ""}{runs}</w:p>'

def cell(text, w=3000, bold=False):
    r = run(text, "<w:b/>" if bold else "")
    return f'<w:tc><w:tcPr><w:tcW w:w="{w}" w:type="dxa"/></w:tcPr>{para(r)}</w:tc>'

def row(cells, header=False):
    tr = '<w:trPr><w:tblHeader/></w:trPr>' if header else ""
    return f'<w:tr w:rsidR="00A1B2C3">{tr}{"".join(cells)}</w:tr>'

IMG = ('<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="1371600" cy="914400"/>'
       '<wp:docPr id="1" name="Picture 1" descr="A red square"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">'
       f'<pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="image1.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId9"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>'
       '<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1371600" cy="914400"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>'
       '</a:graphicData></a:graphic></wp:inline></w:drawing></w:r>')

def word_report():
    body = "".join([
        para(run("Lab Report: Titration of Vinegar"), '<w:pStyle w:val="Title"/>'),
        para('<w:bookmarkStart w:id="0" w:name="_Toc1"/>' + run("1. Aim") + '<w:bookmarkEnd w:id="0"/>', '<w:pStyle w:val="Heading1"/>'),
        para(run("To find the ") + run("concentration", "<w:b/>") + run(" of acetic acid in ") + run("household vinegar", "<w:i/>")
             + run(" by titrating against ") + run("0.1 M NaOH", '<w:u w:val="single"/>') + run(".")),
        para(run("Method", "<w:color w:val=\"1F4E79\"/><w:sz w:val=\"28\"/>"), '<w:pStyle w:val="Heading2"/>'),
        para(run("Rinse the burette."), '<w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>'),
        para(run("Fill it with NaOH."), '<w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>'),
        para(run("Note the start reading."), '<w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>'),
        para(run("Equipment"), '<w:pStyle w:val="Heading2"/>'),
        para(run("Burette, 50 mL"), '<w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr>'),
        para(run("Conical flask"), '<w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr>'),
        para('<w:commentRangeStart w:id="0"/>' + run("Readings") + '<w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r>', '<w:pStyle w:val="Heading2"/>'),
        '<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/><w:tblW w:w="0" w:type="auto"/><w:tblLook w:val="04A0"/></w:tblPr>'
        '<w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>'
        + row([cell("Trial", bold=True), cell("Start (mL)", bold=True), cell("End (mL)", bold=True)], header=True)
        + row([cell("1"), cell("0.0"), cell("24.6")]) + row([cell("2"), cell("0.0"), cell("24.4")]) + '</w:tbl>',
        para(run("Result: ") + '<w:hyperlink r:id="rId8" w:history="1"><w:r><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr><w:t>see the data sheet</w:t></w:r></w:hyperlink>'
             + run(" (page ") + '<w:fldSimple w:instr=" PAGE "><w:r><w:t>1</w:t></w:r></w:fldSimple>' + run(")"), '<w:jc w:val="both"/>'),
        para(IMG, '<w:jc w:val="center"/>'),
        para('<w:r><w:br w:type="page"/></w:r>'),
        para(run("Conclusion"), '<w:pStyle w:val="Heading1"/>'),
        para(run("The vinegar is about 0.82 M."), '<w:jc w:val="right"/>'),
        '<w:sectPr w:rsidR="00A1B2C3"><w:headerReference w:type="default" r:id="rId6"/><w:footerReference w:type="default" r:id="rId7"/>'
        '<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>',
    ])
    doc = f'{DECL}<w:document {NSDECL}><w:body>{body}</w:body></w:document>'
    styles = f'''{DECL}<w:styles xmlns:w="{W}"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri"/><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>
<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:qFormat/><w:rPr><w:sz w:val="52"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:sz w:val="26"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:qFormat/><w:pPr><w:ind w:left="720"/></w:pPr></w:style>
<w:style w:type="table" w:styleId="TableGrid"><w:name w:val="Table Grid"/><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="auto"/></w:tblBorders></w:tblPr></w:style>
</w:styles>'''
    numbering = f'''{DECL}<w:numbering xmlns:w="{W}">
<w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="hybridMultilevel"/><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum>
<w:abstractNum w:abstractNumId="1"><w:multiLevelType w:val="hybridMultilevel"/><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="&#xF0B7;"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr><w:rPr><w:rFonts w:ascii="Symbol" w:hAnsi="Symbol" w:hint="default"/></w:rPr></w:lvl></w:abstractNum>
<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num></w:numbering>'''
    header = f'{DECL}<w:hdr xmlns:w="{W}">{para(run("Chemistry Practical 2026"))}</w:hdr>'
    footer = f'{DECL}<w:ftr xmlns:w="{W}">{para(run("Asha Rao, Class 12B"))}</w:ftr>'
    comments = f'{DECL}<w:comments xmlns:w="{W}"><w:comment w:id="0" w:author="Mr Iyer" w:date="2026-11-20T09:00:00Z" w:initials="MI"><w:p><w:r><w:t>Add the units here.</w:t></w:r></w:p></w:comment></w:comments>'
    footnotes = f'{DECL}<w:footnotes xmlns:w="{W}"><w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote></w:footnotes>'
    settings = f'{DECL}<w:settings xmlns:w="{W}"><w:zoom w:percent="100"/><w:defaultTabStop w:val="720"/><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>'
    fonts = f'{DECL}<w:fonts xmlns:w="{W}"><w:font w:name="Calibri"><w:panose1 w:val="020F0502020204030204"/></w:font></w:fonts>'
    custom = f'{DECL}<b:Sources xmlns:b="http://schemas.openxmlformats.org/officeDocument/2006/bibliography" SelectedStyle="\\APA.XSL"/>'
    props = f'{DECL}<ds:datastoreItem xmlns:ds="http://schemas.openxmlformats.org/officeDocument/2006/customXml" ds:itemID="{{11111111-2222-3333-4444-555555555555}}"/>'
    app = f'{DECL}<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>Microsoft Office Word</Application><Pages>2</Pages><Words>120</Words></Properties>'
    rt = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
    parts = [
        ("[Content_Types].xml", ctypes([("rels", "application/vnd.openxmlformats-package.relationships+xml"), ("xml", "application/xml"), ("png", "image/png")], [
            ("/word/document.xml", "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"),
            ("/word/styles.xml", "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"),
            ("/word/numbering.xml", "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"),
            ("/word/settings.xml", "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"),
            ("/word/fontTable.xml", "application/vnd.openxmlformats-officedocument.wordprocessingml.fontTable+xml"),
            ("/word/header1.xml", "application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"),
            ("/word/footer1.xml", "application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"),
            ("/word/comments.xml", "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"),
            ("/word/footnotes.xml", "application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"),
            ("/word/theme/theme1.xml", "application/vnd.openxmlformats-officedocument.theme+xml"),
            ("/customXml/itemProps1.xml", "application/vnd.openxmlformats-officedocument.customXmlProperties+xml"),
            ("/docProps/core.xml", "application/vnd.openxmlformats-package.core-properties+xml"),
            ("/docProps/app.xml", "application/vnd.openxmlformats-officedocument.extended-properties+xml")])),
        ("_rels/.rels", rels([("rId1", rt + "officeDocument", "word/document.xml", 0),
            ("rId2", "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties", "docProps/core.xml", 0),
            ("rId3", rt + "extended-properties", "docProps/app.xml", 0)])),
        ("docProps/core.xml", CORE("Lab Report")), ("docProps/app.xml", app),
        ("word/document.xml", doc),
        ("word/_rels/document.xml.rels", rels([("rId1", rt + "styles", "styles.xml", 0), ("rId2", rt + "numbering", "numbering.xml", 0),
            ("rId3", rt + "settings", "settings.xml", 0), ("rId4", rt + "fontTable", "fontTable.xml", 0), ("rId5", rt + "theme", "theme/theme1.xml", 0),
            ("rId6", rt + "header", "header1.xml", 0), ("rId7", rt + "footer", "footer1.xml", 0),
            ("rId8", rt + "hyperlink", "https://example.org/data", 1), ("rId9", rt + "image", "media/image1.png", 0),
            ("rId10", rt + "comments", "comments.xml", 0), ("rId11", rt + "footnotes", "footnotes.xml", 0), ("rId12", rt + "customXml", "../customXml/item1.xml", 0)])),
        ("word/styles.xml", styles), ("word/numbering.xml", numbering), ("word/settings.xml", settings), ("word/fontTable.xml", fonts),
        ("word/header1.xml", header), ("word/footer1.xml", footer), ("word/comments.xml", comments), ("word/footnotes.xml", footnotes),
        ("word/theme/theme1.xml", THEME), ("word/media/image1.png", png(48, 32)),
        ("customXml/item1.xml", custom), ("customXml/itemProps1.xml", props),
        ("customXml/_rels/item1.xml.rels", rels([("rId1", rt + "customXmlProps", "itemProps1.xml", 0)])),
    ]
    write("word-report.docx", parts)

def word_minimal():
    """What python-docx or a generator writes: no styles, no numbering, a tab and a line break."""
    doc = (f'{DECL}<w:document xmlns:w="{W}"><w:body>'
        '<w:p><w:r><w:t>Hello</w:t></w:r><w:r><w:tab/><w:t xml:space="preserve"> world</w:t></w:r></w:p>'
        '<w:p><w:r><w:t>Second line</w:t><w:br/><w:t>after a break</w:t></w:r></w:p>'
        '<w:p><w:r><w:t>Last</w:t></w:r></w:p><w:sectPr><w:pgSz w:w="12240" w:h="15840"/></w:sectPr></w:body></w:document>')
    rt = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
    write("word-minimal.docx", [
        ("[Content_Types].xml", ctypes([("rels", "application/vnd.openxmlformats-package.relationships+xml"), ("xml", "application/xml")],
            [("/word/document.xml", "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml")])),
        ("_rels/.rels", rels([("rId1", rt + "officeDocument", "word/document.xml", 0)])),
        ("word/document.xml", doc)])

def word_prefix():
    """The same body under another namespace prefix and with tracked changes, a content control and a text box."""
    X = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
    doc = (f'{DECL}<x:document xmlns:x="{X}" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><x:body>'
        '<x:p><x:r><x:t>Plain</x:t></x:r><x:ins x:id="1" x:author="Mr Iyer" x:date="2026-11-01T00:00:00Z"><x:r><x:t> inserted</x:t></x:r></x:ins>'
        '<x:del x:id="2" x:author="Mr Iyer" x:date="2026-11-01T00:00:00Z"><x:r><x:delText> removed</x:delText></x:r></x:del></x:p>'
        '<x:sdt><x:sdtPr><x:alias x:val="Name"/></x:sdtPr><x:sdtContent><x:p><x:r><x:t>Control content</x:t></x:r></x:p></x:sdtContent></x:sdt>'
        '<x:p><mc:AlternateContent><mc:Choice Requires="wps"><x:r><x:t>boxed</x:t></x:r></mc:Choice><mc:Fallback><x:r><x:t>fallback</x:t></x:r></mc:Fallback></mc:AlternateContent><x:r><x:t>end</x:t></x:r></x:p>'
        '<!-- a comment kept as is --><?custom-pi keep?>'
        '<x:sectPr/></x:body></x:document>')
    rt = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
    write("word-prefix.docx", [
        ("[Content_Types].xml", ctypes([("rels", "application/vnd.openxmlformats-package.relationships+xml"), ("xml", "application/xml")],
            [("/word/document.xml", "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml")])),
        ("_rels/.rels", rels([("rId1", rt + "officeDocument", "word/document.xml", 0)])),
        ("word/document.xml", doc)])

def word_macro():
    rt = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
    doc = f'{DECL}<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>Has a macro</w:t></w:r></w:p></w:body></w:document>'
    write("macro.docm", [
        ("[Content_Types].xml", ctypes([("rels", "application/vnd.openxmlformats-package.relationships+xml"), ("xml", "application/xml"), ("bin", "application/vnd.ms-office.vbaProject")],
            [("/word/document.xml", "application/vnd.ms-word.document.macroEnabled.main+xml")])),
        ("_rels/.rels", rels([("rId1", rt + "officeDocument", "word/document.xml", 0)])),
        ("word/document.xml", doc),
        ("word/_rels/document.xml.rels", rels([("rId1", "http://schemas.microsoft.com/office/2006/relationships/vbaProject", "vbaProject.bin", 0)])),
        ("word/vbaProject.bin", b"\xd0\xcf\x11\xe0 not a real macro project")])

def encrypted():
    name = "EncryptedPackage".encode("utf-16-le")
    blob = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1" + b"\0" * 504 + name + b"\0" * 400
    open(os.path.join(OUT, "encrypted.docx"), "wb").write(blob)
    print("wrote encrypted.docx", len(blob))

# ------------------------------------------------------------------------------ Excel

S = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
RT = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"

def excel_budget():
    strings = ["Item", "Qty", "Price", "Total", "Pens", "Notebooks", "Markers", "Grand total", "Share", "Date bought", "Class budget 2026", "Q1 Sales", "Label"]
    sst = (f'{DECL}<sst xmlns="{S}" count="{len(strings)}" uniqueCount="{len(strings)}">'
           + "".join(f'<si><t>{s}</t></si>' for s in strings) + '</sst>')
    styles = f'''{DECL}<styleSheet xmlns="{S}"><numFmts count="2"><numFmt numFmtId="164" formatCode="&quot;₹&quot;#,##0.00"/><numFmt numFmtId="165" formatCode="yyyy\\-mm\\-dd"/></numFmts>
<fonts count="2"><font><sz val="11"/><color theme="1"/><name val="Calibri"/><family val="2"/></font><font><b/><sz val="11"/><color theme="1"/><name val="Calibri"/><family val="2"/></font></fonts>
<fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>
<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>
<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
<cellXfs count="5"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/>
<xf numFmtId="164" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/><xf numFmtId="10" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/>
<xf numFmtId="165" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/></cellXfs>
<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles><dxfs count="1"><dxf><font><color rgb="FF9C0006"/></font></dxf></dxfs></styleSheet>'''
    def c(ref, v=None, s=None, t=None, f=None):
        a = f' s="{s}"' if s is not None else ""
        a += f' t="{t}"' if t else ""
        inner = (f"<f{f[1]}>{f[0]}</f>" if f else "") + (f"<v>{v}</v>" if v is not None else "")
        return f'<c r="{ref}"{a}>{inner}</c>'
    rows = [
        f'<row r="1" spans="1:5" ht="18" customHeight="1">{c("A1", 0, 1, "s")}{c("B1", 1, 1, "s")}{c("C1", 2, 1, "s")}{c("D1", 3, 1, "s")}{c("E1", 8, 1, "s")}</row>',
        f'<row r="2" spans="1:5">{c("A2", 4, None, "s")}{c("B2", 10)}{c("C2", 12.5, 2)}{c("D2", 125, 2, f=("B2*C2", ' t="shared" ref="D2:D4" si="0"'))}{c("E2", 0.2, 3, f=("D2/$D$5", ""))}</row>',
        f'<row r="3" spans="1:5">{c("A3", 5, None, "s")}{c("B3", 4)}{c("C3", 40, 2)}{c("D3", 160, 2, f=("", ' t="shared" si="0"'))}{c("E3", 0.256, 3, f=("D3/$D$5", ""))}</row>',
        f'<row r="4" spans="1:5">{c("A4", 6, None, "s")}{c("B4", 6)}{c("C4", 22.75, 2)}{c("D4", 136.5, 2, f=("", ' t="shared" si="0"'))}{c("E4", 0.2184, 3, f=("D4/$D$5", ""))}</row>',
        f'<row r="5" spans="1:5">{c("A5", 7, 1, "s")}{c("B5", 20, f=("SUM(B2:B4)", ""))}{c("D5", 421.5, 2, f=("SUM(D2:D4)", ""))}{c("E5", 0.6744, 3, f=("SUM(E2:E4)", ""))}</row>',
        f'<row r="7" spans="1:2">{c("A7", 9, None, "s")}{c("B7", 46000, 4)}</row>',
        f'<row r="8" spans="1:2">{c("A8", 12, None, "s")}<c r="B8" t="str"><f>_xlfn.CONCAT(A2," ",A3)</f><v>Pens Notebooks</v></c></row>',
    ]
    sheet1 = (f'{DECL}<worksheet xmlns="{S}" xmlns:r="{RT[:-1]}" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:x14ac="http://schemas.microsoft.com/office/spreadsheetml/2009/9/ac" mc:Ignorable="x14ac">'
        '<dimension ref="A1:E8"/><sheetViews><sheetView tabSelected="1" workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews>'
        '<sheetFormatPr defaultRowHeight="15" x14ac:dyDescent="0.25"/><cols><col min="1" max="1" width="18.7109375" customWidth="1"/><col min="3" max="4" width="12" customWidth="1"/></cols>'
        f'<sheetData>{"".join(rows)}</sheetData><mergeCells count="1"><mergeCell ref="A9:D9"/></mergeCells>'
        '<conditionalFormatting sqref="D2:D4"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>150</formula></cfRule></conditionalFormatting>'
        '<dataValidations count="1"><dataValidation type="whole" allowBlank="1" showErrorMessage="1" sqref="B2:B4"><formula1>0</formula1><formula2>1000</formula2></dataValidation></dataValidations>'
        '<pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/><drawing r:id="rId1"/></worksheet>')
    sheet2 = (f'{DECL}<worksheet xmlns="{S}" xmlns:r="{RT[:-1]}"><dimension ref="A1:B3"/><sheetViews><sheetView workbookViewId="0"/></sheetViews><sheetFormatPr defaultRowHeight="15"/>'
        f'<sheetData><row r="1">{c("A1", 11, None, "s")}{c("B1", 421.5, 2, f=("Sheet1!D5", ""))}</row>'
        f'<row r="2"><c r="A2" t="inlineStr"><is><t>Half</t></is></c>{c("B2", 210.75, f=("B1/2", ""))}</row>'
        f'<row r="3"><c r="A3" t="b"><v>1</v></c><c r="B3" t="e"><f>1/0</f><v>#DIV/0!</v></c></row></sheetData>'
        '<pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/></worksheet>')
    wb = (f'{DECL}<workbook xmlns="{S}" xmlns:r="{RT[:-1]}"><fileVersion appName="xl" lastEdited="7" lowestEdited="7" rupBuild="22228"/><workbookPr defaultThemeVersion="166925"/>'
        '<bookViews><workbookView xWindow="0" yWindow="0" windowWidth="20000" windowHeight="9000"/></bookViews>'
        '<sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/><sheet name="Summary" sheetId="2" r:id="rId2"/></sheets>'
        '<definedNames><definedName name="Total">Sheet1!$D$5</definedName></definedNames><calcPr calcId="191029"/></workbook>')
    chart = (f'{DECL}<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:plotArea>'
        '<c:barChart><c:barDir val="col"/><c:ser><c:idx val="0"/><c:order val="0"/><c:tx><c:strRef><c:f>Sheet1!$D$1</c:f></c:strRef></c:tx>'
        '<c:cat><c:strRef><c:f>Sheet1!$A$2:$A$4</c:f></c:strRef></c:cat><c:val><c:numRef><c:f>Sheet1!$D$2:$D$4</c:f></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>')
    drawing = (f'{DECL}<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:r="{RT[:-1]}">'
        '<xdr:twoCellAnchor><xdr:from><xdr:col>6</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>13</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>16</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>'
        '<xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="Chart 1"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm>'
        '<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart r:id="rId1"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>')
    calc = f'{DECL}<calcChain xmlns="{S}"><c r="D2" i="1"/><c r="D3" i="1"/><c r="D4" i="1"/><c r="B5" i="1"/><c r="D5" i="1"/><c r="E2" i="1"/><c r="E3" i="1"/><c r="E4" i="1"/><c r="E5" i="1"/><c r="B8" i="1"/><c r="B1" i="2"/><c r="B2" i="2"/><c r="B3" i="2"/></calcChain>'
    app = f'{DECL}<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"><Application>Microsoft Excel</Application><TitlesOfParts><vt:vector size="2" baseType="lpstr"><vt:lpstr>Sheet1</vt:lpstr><vt:lpstr>Summary</vt:lpstr></vt:vector></TitlesOfParts></Properties>'
    parts = [
        ("[Content_Types].xml", ctypes([("rels", "application/vnd.openxmlformats-package.relationships+xml"), ("xml", "application/xml")], [
            ("/xl/workbook.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"),
            ("/xl/worksheets/sheet1.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"),
            ("/xl/worksheets/sheet2.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"),
            ("/xl/theme/theme1.xml", "application/vnd.openxmlformats-officedocument.theme+xml"),
            ("/xl/styles.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"),
            ("/xl/sharedStrings.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"),
            ("/xl/calcChain.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.calcChain+xml"),
            ("/xl/drawings/drawing1.xml", "application/vnd.openxmlformats-officedocument.drawing+xml"),
            ("/xl/charts/chart1.xml", "application/vnd.openxmlformats-officedocument.drawingml.chart+xml"),
            ("/docProps/core.xml", "application/vnd.openxmlformats-package.core-properties+xml"),
            ("/docProps/app.xml", "application/vnd.openxmlformats-officedocument.extended-properties+xml")])),
        ("_rels/.rels", rels([("rId1", RT + "officeDocument", "xl/workbook.xml", 0),
            ("rId2", "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties", "docProps/core.xml", 0),
            ("rId3", RT + "extended-properties", "docProps/app.xml", 0)])),
        ("docProps/core.xml", CORE("Class budget")), ("docProps/app.xml", app),
        ("xl/workbook.xml", wb),
        ("xl/_rels/workbook.xml.rels", rels([("rId1", RT + "worksheet", "worksheets/sheet1.xml", 0), ("rId2", RT + "worksheet", "worksheets/sheet2.xml", 0),
            ("rId3", RT + "theme", "theme/theme1.xml", 0), ("rId4", RT + "styles", "styles.xml", 0), ("rId5", RT + "sharedStrings", "sharedStrings.xml", 0), ("rId6", RT + "calcChain", "calcChain.xml", 0)])),
        ("xl/worksheets/sheet1.xml", sheet1), ("xl/worksheets/sheet2.xml", sheet2),
        ("xl/worksheets/_rels/sheet1.xml.rels", rels([("rId1", RT + "drawing", "../drawings/drawing1.xml", 0)])),
        ("xl/drawings/drawing1.xml", drawing), ("xl/drawings/_rels/drawing1.xml.rels", rels([("rId1", RT + "chart", "../charts/chart1.xml", 0)])),
        ("xl/charts/chart1.xml", chart), ("xl/theme/theme1.xml", THEME), ("xl/styles.xml", styles), ("xl/sharedStrings.xml", sst), ("xl/calcChain.xml", calc),
    ]
    write("excel-budget.xlsx", parts)

def excel_minimal():
    sheet = (f'{DECL}<worksheet xmlns="{S}"><sheetData><row r="1"><c r="A1"><v>2</v></c><c r="B1"><v>3</v></c><c r="C1"><f>A1+B1</f><v>5</v></c></row></sheetData></worksheet>')
    wb = f'{DECL}<workbook xmlns="{S}" xmlns:r="{RT[:-1]}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>'
    write("excel-minimal.xlsx", [
        ("[Content_Types].xml", ctypes([("rels", "application/vnd.openxmlformats-package.relationships+xml"), ("xml", "application/xml")],
            [("/xl/workbook.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"), ("/xl/worksheets/sheet1.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml")])),
        ("_rels/.rels", rels([("rId1", RT + "officeDocument", "xl/workbook.xml", 0)])),
        ("xl/workbook.xml", wb), ("xl/_rels/workbook.xml.rels", rels([("rId1", RT + "worksheet", "worksheets/sheet1.xml", 0)])),
        ("xl/worksheets/sheet1.xml", sheet)])

def excel_macro():
    wb = f'{DECL}<workbook xmlns="{S}" xmlns:r="{RT[:-1]}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>'
    sheet = f'{DECL}<worksheet xmlns="{S}"><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData></worksheet>'
    write("macro.xlsm", [
        ("[Content_Types].xml", ctypes([("rels", "application/vnd.openxmlformats-package.relationships+xml"), ("xml", "application/xml"), ("bin", "application/vnd.ms-office.vbaProject")],
            [("/xl/workbook.xml", "application/vnd.ms-excel.sheet.macroEnabled.main+xml"), ("/xl/worksheets/sheet1.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml")])),
        ("_rels/.rels", rels([("rId1", RT + "officeDocument", "xl/workbook.xml", 0)])),
        ("xl/workbook.xml", wb),
        ("xl/_rels/workbook.xml.rels", rels([("rId1", RT + "worksheet", "worksheets/sheet1.xml", 0), ("rId2", "http://schemas.microsoft.com/office/2006/relationships/vbaProject", "vbaProject.bin", 0)])),
        ("xl/worksheets/sheet1.xml", sheet), ("xl/vbaProject.bin", b"\xd0\xcf\x11\xe0 not a real macro project")])

if __name__ == "__main__":
    word_report(); word_minimal(); word_prefix(); word_macro(); encrypted()
    excel_budget(); excel_minimal(); excel_macro()
