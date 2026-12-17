// The editor's schema maps one-to-one onto the internal document format
// (core/pikko-doc: `Document`, `Block`, `Run`), so what the person sees is
// exactly what is saved and exported.
//
//   heading (1-3), paragraph (alignment)   <->  Block::Heading, Block::Paragraph
//   bullet_list / ordered_list + list_item <->  Block::List (one paragraph per item)
//   table / table_row / table_cell         <->  Block::Table (a cell is one run list)
//   image, page_break                      <->  Block::Image, Block::PageBreak
//   marks: strong, em, underline, link, font, size, color  <->  Run
//
// `toInternal(fromInternal(d))` equals `d` for a document with normal runs
// (runs with the same formatting next to each other are one run, and empty
// runs are not kept; both are what the format's own writers produce).
// Only what the schema has can be pasted: an unknown node or mark is dropped,
// a link must be https or mailto (what the format allows), and a picture must
// be one this window holds. `<script>` and `<style>` are never parsed.
import { type DOMOutputSpec, type Mark, type MarkSpec, type Node as PMNode, Schema } from "prosemirror-model";
import { tableNodes } from "prosemirror-tables";

export type Font = "Calibri" | "Cambria" | "Arial" | "TimesNewRoman" | "CourierNew";
export const FONTS: readonly Font[] = ["Calibri", "Cambria", "Arial", "TimesNewRoman", "CourierNew"];
export const FONT_LABEL: Record<Font, string> = {
  Calibri: "Calibri",
  Cambria: "Cambria",
  Arial: "Arial",
  TimesNewRoman: "Times New Roman",
  CourierNew: "Courier New",
};
export type Align = "Left" | "Center" | "Right" | "Justify";
export const ALIGNS: readonly Align[] = ["Left", "Center", "Right", "Justify"];

export interface Rgb {
  r: number;
  g: number;
  b: number;
}

export interface Run {
  text: string;
  bold: boolean;
  italic: boolean;
  underline: boolean;
  font: Font | null;
  size_pt: number | null;
  color: Rgb | null;
  link: string | null;
}

export type Block =
  | { type: "heading"; level: number; runs: Run[] }
  | { type: "paragraph"; align: Align; runs: Run[] }
  | { type: "list"; ordered: boolean; items: Run[][] }
  | { type: "table"; header_rows: number; rows: Run[][][] }
  | { type: "image"; asset: string; alt: string; width_pct: number }
  | { type: "page_break" };

export interface Document {
  format_version: number;
  title: string;
  page: "A4" | "Letter";
  blocks: Block[];
}

/** The address a picture is served at. */
export const ASSET_URL = "pikko://app/docs/asset/";
const ASSET_ID = /^[0-9a-f]{64}$/;

/** What the format allows for a link (core/pikko-doc `check_link`). */
export function safeLink(href: string): boolean {
  const lower = href.toLowerCase();
  const rest = lower.startsWith("https:") ? lower.slice(6) : lower.startsWith("mailto:") ? lower.slice(7) : null;
  return rest !== null && rest !== "" && !/[\u0000- \u007f-\u009f]/u.test(href);
}

/** Pictures this window holds (the host kept them); a pasted picture of any other id is dropped. */
export const knownAssets = new Set<string>();

const fontOf = (family: string): Font | null => {
  const f = family.toLowerCase();
  if (f.includes("calibri") || f.includes("carlito")) return "Calibri";
  if (f.includes("cambria") || f.includes("caladea")) return "Cambria";
  if (f.includes("times") || f.includes("liberation serif")) return "TimesNewRoman";
  if (f.includes("courier") || f.includes("liberation mono")) return "CourierNew";
  if (f.includes("arial") || f.includes("liberation sans") || f.includes("helvetica")) return "Arial";
  return null;
};

const alignOf = (el: HTMLElement): Align => {
  const a = el.style.textAlign;
  return a === "center" ? "Center" : a === "right" ? "Right" : a === "justify" ? "Justify" : "Left";
};

const marks: Record<string, MarkSpec> = {
  link: {
    attrs: { href: {} },
    inclusive: false,
    parseDOM: [
      {
        tag: "a[href]",
        getAttrs: (dom) => {
          const href = (dom as HTMLElement).getAttribute("href") ?? "";
          return safeLink(href) ? { href } : false;
        },
      },
    ],
    toDOM: (m): DOMOutputSpec => ["a", { href: String(m.attrs.href), rel: "noopener noreferrer" }, 0],
  },
  strong: {
    parseDOM: [
      { tag: "strong" },
      { tag: "b", getAttrs: (dom) => (dom as HTMLElement).style.fontWeight !== "normal" && null },
      { style: "font-weight=bold" },
      { style: "font-weight", getAttrs: (v) => /^(bold(er)?|[5-9]\d{2,})$/.test(String(v)) && null },
    ],
    toDOM: (): DOMOutputSpec => ["strong", 0],
  },
  em: {
    parseDOM: [{ tag: "i" }, { tag: "em" }, { style: "font-style=italic" }],
    toDOM: (): DOMOutputSpec => ["em", 0],
  },
  underline: {
    parseDOM: [{ tag: "u" }, { style: "text-decoration", getAttrs: (v) => String(v).includes("underline") && null }],
    toDOM: (): DOMOutputSpec => ["u", 0],
  },
  font: {
    attrs: { font: {} },
    parseDOM: [
      {
        style: "font-family",
        getAttrs: (v) => {
          const font = fontOf(String(v));
          return font === null ? false : { font };
        },
      },
    ],
    toDOM: (m): DOMOutputSpec => ["span", { "data-font": String(m.attrs.font) }, 0],
  },
  size: {
    attrs: { pt: {} },
    parseDOM: [
      {
        style: "font-size",
        getAttrs: (v) => {
          const m = /^(\d+(?:\.\d+)?)pt$/.exec(String(v));
          const pt = m ? Math.round(Number(m[1])) : 0;
          return pt >= 1 && pt <= 200 ? { pt } : false;
        },
      },
    ],
    toDOM: (m): DOMOutputSpec => ["span", { style: `font-size:${Number(m.attrs.pt)}pt` }, 0],
  },
  color: {
    attrs: { r: {}, g: {}, b: {} },
    parseDOM: [
      {
        style: "color",
        getAttrs: (v) => {
          const m = /^rgb\((\d+),\s*(\d+),\s*(\d+)\)$/.exec(String(v));
          if (!m) return false;
          const [r, g, b] = [Number(m[1]), Number(m[2]), Number(m[3])];
          return r < 256 && g < 256 && b < 256 ? { r, g, b } : false;
        },
      },
    ],
    toDOM: (m): DOMOutputSpec => ["span", { style: `color:rgb(${Number(m.attrs.r)},${Number(m.attrs.g)},${Number(m.attrs.b)})` }, 0],
  },
};

const cells = tableNodes({ tableGroup: "block", cellContent: "paragraph", cellAttributes: {} });

export const schema = new Schema({
  nodes: {
    doc: {
      content: "block*",
      attrs: { title: { default: "Untitled" }, page: { default: "A4" }, formatVersion: { default: 1 } },
    },
    paragraph: {
      group: "block",
      content: "inline*",
      attrs: { align: { default: "Left" } },
      parseDOM: [{ tag: "p", getAttrs: (dom) => ({ align: alignOf(dom as HTMLElement) }) }],
      toDOM: (n): DOMOutputSpec => ["p", { style: `text-align:${String(n.attrs.align).toLowerCase()}` }, 0],
    },
    heading: {
      group: "block",
      content: "inline*",
      attrs: { level: { default: 1 } },
      defining: true,
      parseDOM: [1, 2, 3].map((level) => ({ tag: `h${level}`, attrs: { level } })),
      toDOM: (n): DOMOutputSpec => [`h${Number(n.attrs.level)}`, 0],
    },
    bullet_list: { group: "block", content: "list_item+", parseDOM: [{ tag: "ul" }], toDOM: (): DOMOutputSpec => ["ul", 0] },
    ordered_list: { group: "block", content: "list_item+", parseDOM: [{ tag: "ol" }], toDOM: (): DOMOutputSpec => ["ol", 0] },
    list_item: { content: "paragraph", defining: true, parseDOM: [{ tag: "li" }], toDOM: (): DOMOutputSpec => ["li", 0] },
    table: {
      ...cells.table,
      attrs: { headerRows: { default: 0 } },
      toDOM: (n): DOMOutputSpec => ["table", { class: Number(n.attrs.headerRows) > 0 ? "has-header" : "" }, ["tbody", 0]],
    },
    table_row: cells.table_row,
    // The format has no row-span or column-span, so a pasted span is dropped
    // (the cell parse rules here read no attributes). A pasted header cell is
    // an ordinary cell as far as the format goes; header rows are the table's.
    table_cell: { ...cells.table_cell, parseDOM: [{ tag: "td" }] },
    table_header: { ...cells.table_header, parseDOM: [{ tag: "th" }] },
    image: {
      group: "block",
      atom: true,
      draggable: false,
      attrs: { asset: {}, alt: { default: "" }, widthPct: { default: 100 } },
      parseDOM: [
        {
          tag: "img[data-asset]",
          getAttrs: (dom) => {
            const el = dom as HTMLElement;
            const asset = el.getAttribute("data-asset") ?? "";
            if (!ASSET_ID.test(asset) || !knownAssets.has(asset)) return false;
            const pct = Number(/^(\d+)%$/.exec(el.style.width)?.[1] ?? 100);
            return { asset, alt: el.getAttribute("alt") ?? "", widthPct: Math.min(100, Math.max(1, pct)) };
          },
        },
      ],
      toDOM: (n): DOMOutputSpec => [
        "img",
        {
          src: `${ASSET_URL}${String(n.attrs.asset)}`,
          alt: String(n.attrs.alt),
          "data-asset": String(n.attrs.asset),
          style: `width:${Number(n.attrs.widthPct)}%`,
        },
      ],
    },
    page_break: {
      group: "block",
      atom: true,
      parseDOM: [{ tag: "hr.page-break" }],
      toDOM: (): DOMOutputSpec => ["hr", { class: "page-break" }],
    },
    text: { group: "inline" },
  },
  marks,
});

// ------------------------------------------------------------------ runs

const markedRun = (r: Run): Mark[] => {
  const m: Mark[] = [];
  if (r.link !== null) m.push(schema.marks.link!.create({ href: r.link }));
  if (r.bold) m.push(schema.marks.strong!.create());
  if (r.italic) m.push(schema.marks.em!.create());
  if (r.underline) m.push(schema.marks.underline!.create());
  if (r.font !== null) m.push(schema.marks.font!.create({ font: r.font }));
  if (r.size_pt !== null) m.push(schema.marks.size!.create({ pt: r.size_pt }));
  if (r.color !== null) m.push(schema.marks.color!.create({ r: r.color.r, g: r.color.g, b: r.color.b }));
  return m;
};

const textOf = (runs: Run[]): PMNode[] => runs.filter((r) => r.text !== "").map((r) => schema.text(r.text, markedRun(r)));

const paragraphOf = (runs: Run[], align: Align = "Left"): PMNode => schema.nodes.paragraph!.create({ align }, textOf(runs));

/** An internal document as an editor document. */
export function fromInternal(d: Document): PMNode {
  const n = schema.nodes;
  const blocks = d.blocks.map((b): PMNode => {
    switch (b.type) {
      case "heading":
        return n.heading!.create({ level: b.level }, textOf(b.runs));
      case "paragraph":
        return paragraphOf(b.runs, b.align);
      case "list":
        return (b.ordered ? n.ordered_list! : n.bullet_list!).create(
          null,
          b.items.map((item) => n.list_item!.create(null, paragraphOf(item))),
        );
      case "table":
        return n.table!.create(
          { headerRows: b.header_rows },
          b.rows.map((row) => n.table_row!.create(null, row.map((cell) => n.table_cell!.create(null, paragraphOf(cell))))),
        );
      case "image":
        return n.image!.create({ asset: b.asset, alt: b.alt, widthPct: b.width_pct });
      case "page_break":
        return n.page_break!.create();
    }
  });
  return n.doc!.create({ title: d.title, page: d.page, formatVersion: d.format_version }, blocks);
}

const FONT_SET = new Set<string>(FONTS);

/** The runs of a text block: neighbours with the same formatting are one run. */
function runsOf(block: PMNode): Run[] {
  const runs: Run[] = [];
  block.forEach((child) => {
    if (!child.isText || !child.text) return;
    const run: Run = {
      text: child.text,
      bold: false,
      italic: false,
      underline: false,
      font: null,
      size_pt: null,
      color: null,
      link: null,
    };
    for (const m of child.marks) {
      switch (m.type.name) {
        case "strong":
          run.bold = true;
          break;
        case "em":
          run.italic = true;
          break;
        case "underline":
          run.underline = true;
          break;
        case "link":
          run.link = String(m.attrs.href);
          break;
        case "font":
          run.font = FONT_SET.has(String(m.attrs.font)) ? (m.attrs.font as Font) : null;
          break;
        case "size":
          run.size_pt = Number(m.attrs.pt);
          break;
        case "color":
          run.color = { r: Number(m.attrs.r), g: Number(m.attrs.g), b: Number(m.attrs.b) };
          break;
      }
    }
    const last = runs[runs.length - 1];
    if (last && sameFormat(last, run)) last.text += run.text;
    else runs.push(run);
  });
  return runs;
}

const sameFormat = (a: Run, b: Run): boolean =>
  a.bold === b.bold &&
  a.italic === b.italic &&
  a.underline === b.underline &&
  a.font === b.font &&
  a.size_pt === b.size_pt &&
  a.link === b.link &&
  a.color?.r === b.color?.r &&
  a.color?.g === b.color?.g &&
  a.color?.b === b.color?.b;

/** An editor document as an internal one. */
export function toInternal(doc: PMNode): Document {
  const blocks: Block[] = [];
  doc.forEach((node) => {
    switch (node.type.name) {
      case "heading":
        blocks.push({ type: "heading", level: Math.min(3, Math.max(1, Number(node.attrs.level))), runs: runsOf(node) });
        break;
      case "paragraph":
        blocks.push({ type: "paragraph", align: ALIGNS.includes(node.attrs.align as Align) ? (node.attrs.align as Align) : "Left", runs: runsOf(node) });
        break;
      case "bullet_list":
      case "ordered_list": {
        const items: Run[][] = [];
        node.forEach((li) => items.push(li.firstChild ? runsOf(li.firstChild) : []));
        blocks.push({ type: "list", ordered: node.type.name === "ordered_list", items });
        break;
      }
      case "table": {
        const rows: Run[][][] = [];
        node.forEach((row) => {
          const cellsOfRow: Run[][] = [];
          row.forEach((cell) => cellsOfRow.push(cell.firstChild ? runsOf(cell.firstChild) : []));
          rows.push(cellsOfRow);
        });
        blocks.push({ type: "table", header_rows: Math.min(rows.length, Math.max(0, Number(node.attrs.headerRows))), rows });
        break;
      }
      case "image":
        blocks.push({
          type: "image",
          asset: String(node.attrs.asset),
          alt: String(node.attrs.alt),
          width_pct: Math.min(100, Math.max(1, Number(node.attrs.widthPct))),
        });
        break;
      case "page_break":
        blocks.push({ type: "page_break" });
        break;
    }
  });
  const page = doc.attrs.page === "Letter" ? "Letter" : "A4";
  return { format_version: Number(doc.attrs.formatVersion), title: String(doc.attrs.title), page, blocks };
}
