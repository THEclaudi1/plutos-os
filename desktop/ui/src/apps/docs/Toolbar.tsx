// The formatting toolbar. Every control is a real button or select with a
// name, so it works with the keyboard and a screen reader: the bar is one tab
// stop (arrow keys move along it, Home and End jump), Esc in the editor lands
// here, and Esc in the bar goes back to the text.
import type { Command } from "prosemirror-state";
import type { EditorView } from "prosemirror-view";
import { useEffect, useRef, useState } from "preact/hooks";
import { redo, redoDepth, undo, undoDepth } from "prosemirror-history";
import { toggleMark } from "prosemirror-commands";
import { addColumnAfter, addRowAfter, deleteColumn, deleteRow, deleteTable, isInTable } from "prosemirror-tables";
import {
  blockKind,
  currentAlign,
  inList,
  insertPageBreak,
  insertTable,
  linkFrom,
  markActive,
  markAttr,
  selectedImage,
  setAlign,
  setHeaderRows,
  setHeading,
  setImage,
  setLink,
  setMark,
  setParagraph,
  tableHeaderRows,
  toggleList,
} from "./commands";
import { ALIGNS, type Align, FONT_LABEL, FONTS, type Font, schema } from "./schema";
import { word } from "../office/words";

const COLOURS: { label: string; rgb: { r: number; g: number; b: number } | null }[] = [
  { label: "Automatic", rgb: null },
  { label: "Black", rgb: { r: 0, g: 0, b: 0 } },
  { label: "Grey", rgb: { r: 89, g: 89, b: 89 } },
  { label: "Red", rgb: { r: 192, g: 0, b: 0 } },
  { label: "Blue", rgb: { r: 0, g: 70, b: 170 } },
  { label: "Green", rgb: { r: 0, g: 112, b: 60 } },
];
const SIZES = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36];
const WIDTHS = [25, 50, 75, 100];

const m = schema.marks;
const n = schema.nodes;

interface Props {
  view: EditorView | null;
  /** Changes with every editor transaction, so the bar redraws. */
  rev: number;
  /** Opens the picture chooser (the host's dialog). */
  onAddImage(): void;
  /** Words for what went wrong in the bar. */
  onProblem(text: string): void;
}

/** What a bar button needs: the editor and the command's name. */
function useRun(view: EditorView | null) {
  return (cmd: Command) => {
    if (!view) return;
    cmd(view.state, view.dispatch, view);
    view.focus();
  };
}

/** Keeps the text's selection while a button is pressed with the mouse. */
const keep = (e: MouseEvent) => e.preventDefault();

function Btn(p: { label: string; on?: boolean; off?: boolean; onClick: () => void; children: string; papKey?: string }) {
  return (
    <button
      type="button"
      class="tb"
      data-pap-key={p.papKey}
      aria-label={p.label}
      title={p.label}
      aria-pressed={p.on === undefined ? undefined : p.on}
      aria-disabled={p.off ? "true" : undefined}
      onMouseDown={keep}
      onClick={() => {
        if (!p.off) p.onClick();
      }}
    >
      {p.children}
    </button>
  );
}

export function Toolbar({ view, rev, onAddImage, onProblem }: Props) {
  const bar = useRef<HTMLDivElement>(null);
  const active = useRef(0);
  const [linking, setLinking] = useState(false);
  const [href, setHref] = useState("");
  const run = useRun(view);
  const state = view?.state;

  // Roving focus: one tab stop for the whole bar.
  useEffect(() => {
    const items = bar.current?.querySelectorAll<HTMLElement>("button, select, input");
    items?.forEach((el, i) => {
      el.tabIndex = i === Math.min(active.current, items.length - 1) ? 0 : -1;
    });
  });

  const items = () => Array.from(bar.current?.querySelectorAll<HTMLElement>("button, select, input") ?? []);
  const focusAt = (i: number) => {
    const list = items();
    if (list.length === 0) return;
    const k = (i + list.length) % list.length;
    active.current = k;
    list.forEach((el, j) => {
      el.tabIndex = j === k ? 0 : -1;
    });
    list[k]?.focus();
  };

  const onKeyDown = (e: KeyboardEvent) => {
    const target = e.target as HTMLElement;
    if (e.key === "Escape") {
      e.preventDefault();
      if (linking) setLinking(false);
      view?.focus();
      return;
    }
    if (target.tagName !== "BUTTON") return;
    const at = items().indexOf(target);
    if (e.key === "ArrowRight") {
      e.preventDefault();
      focusAt(at + 1);
    } else if (e.key === "ArrowLeft") {
      e.preventDefault();
      focusAt(at - 1);
    } else if (e.key === "Home") {
      e.preventDefault();
      focusAt(0);
    } else if (e.key === "End") {
      e.preventDefault();
      focusAt(-1);
    }
  };

  const mark = (name: "strong" | "em" | "underline") => (state && view ? markActive(state, m[name]!) : false);
  const inTable = state ? isInTable(state) : false;
  const image = state ? selectedImage(state) : null;
  const kind = state ? blockKind(state) : "paragraph";
  const list = state ? inList(state) : null;
  const font = state ? (markAttr(state, m.font!, "font") as Font | null) : null;
  const size = state ? (markAttr(state, m.size!, "pt") as number | null) : null;
  const colour = state ? (markAttr(state, m.color!, "r") as number | null) : null;
  const align: Align = state ? currentAlign(state) : "Left";

  const applyLink = () => {
    const target = linkFrom(href);
    if (target === null) {
      onProblem("A link must start with https:// or mailto:.");
      return;
    }
    run(setLink(target));
    setLinking(false);
    setHref("");
  };

  return (
    <div class="toolbar" role="toolbar" aria-label="Formatting" data-rev={rev} ref={bar} onKeyDown={onKeyDown}>
      <div class="tb-group" role="group" aria-label="History">
        <Btn label={word("undo")} papKey="undo" off={!state || undoDepth(state) === 0} onClick={() => run(undo)}>
          ↶
        </Btn>
        <Btn label={word("redo")} papKey="redo" off={!state || redoDepth(state) === 0} onClick={() => run(redo)}>
          ↷
        </Btn>
      </div>
      <div class="tb-group" role="group" aria-label="Text style">
        <select
          class="tb-select"
          aria-label="Paragraph style"
          value={kind}
          onChange={(e) => {
            const v = (e.target as HTMLSelectElement).value;
            run(v === "heading1" ? setHeading(1) : v === "heading2" ? setHeading(2) : v === "heading3" ? setHeading(3) : setParagraph);
          }}
        >
          <option value="paragraph">Paragraph</option>
          <option value="heading1">Heading 1</option>
          <option value="heading2">Heading 2</option>
          <option value="heading3">Heading 3</option>
          {kind === "other" && <option value="other">Other</option>}
        </select>
        <select
          class="tb-select"
          aria-label="Font"
          value={font ?? ""}
          onChange={(e) => {
            const v = (e.target as HTMLSelectElement).value;
            run(setMark(m.font!, v === "" ? null : { font: v }));
          }}
        >
          <option value="">Default font</option>
          {FONTS.map((f) => (
            <option key={f} value={f}>
              {FONT_LABEL[f]}
            </option>
          ))}
        </select>
        <select
          class="tb-select narrow"
          aria-label="Text size"
          value={size === null ? "" : String(size)}
          onChange={(e) => {
            const v = (e.target as HTMLSelectElement).value;
            run(setMark(m.size!, v === "" ? null : { pt: Number(v) }));
          }}
        >
          <option value="">Size</option>
          {SIZES.map((s) => (
            <option key={s} value={String(s)}>
              {s}
            </option>
          ))}
        </select>
        <select
          class="tb-select"
          aria-label="Text colour"
          value={colour === null ? "" : (COLOURS.find((c) => c.rgb?.r === colour)?.label ?? "")}
          onChange={(e) => {
            const label = (e.target as HTMLSelectElement).value;
            const c = COLOURS.find((x) => x.label === label)?.rgb ?? null;
            run(setMark(m.color!, c));
          }}
        >
          <option value="">Colour</option>
          {COLOURS.map((c) => (
            <option key={c.label} value={c.label}>
              {c.label}
            </option>
          ))}
        </select>
      </div>
      <div class="tb-group" role="group" aria-label="Character">
        <Btn label={word("bold")} papKey="bold" on={mark("strong")} onClick={() => run(toggleMark(m.strong!))}>
          B
        </Btn>
        <Btn label={word("italic")} papKey="italic" on={mark("em")} onClick={() => run(toggleMark(m.em!))}>
          I
        </Btn>
        <Btn label="Underline" on={mark("underline")} onClick={() => run(toggleMark(m.underline!))}>
          U
        </Btn>
        <Btn label="Link" on={linking || (state ? markActive(state, m.link!) : false)} onClick={() => setLinking(!linking)}>
          ⛓
        </Btn>
      </div>
      <div class="tb-group" role="group" aria-label="Paragraph">
        {ALIGNS.map((a) => (
          <Btn key={a} label={`Align ${a.toLowerCase()}`} on={align === a} onClick={() => run(setAlign(a))}>
            {a === "Left" ? "⇤" : a === "Center" ? "↔" : a === "Right" ? "⇥" : "☰"}
          </Btn>
        ))}
        <Btn label="Bulleted list" on={list === n.bullet_list} onClick={() => run(toggleList(n.bullet_list!))}>
          •
        </Btn>
        <Btn label="Numbered list" on={list === n.ordered_list} onClick={() => run(toggleList(n.ordered_list!))}>
          1.
        </Btn>
      </div>
      <div class="tb-group" role="group" aria-label="Insert">
        <Btn label="Insert table" off={inTable} onClick={() => run(insertTable())}>
          ▦
        </Btn>
        <Btn label="Insert picture" onClick={onAddImage}>
          ▣
        </Btn>
        <Btn label="Insert page break" onClick={() => run(insertPageBreak())}>
          ⏎
        </Btn>
      </div>
      {inTable && (
        <div class="tb-group" role="group" aria-label="Table">
          <Btn label="Add row below" onClick={() => run(addRowAfter)}>
            +row
          </Btn>
          <Btn label="Add column after" onClick={() => run(addColumnAfter)}>
            +col
          </Btn>
          <Btn label="Delete row" onClick={() => run(deleteRow)}>
            −row
          </Btn>
          <Btn label="Delete column" onClick={() => run(deleteColumn)}>
            −col
          </Btn>
          <Btn
            label="Header row"
            on={state ? tableHeaderRows(state) > 0 : false}
            onClick={() => run(setHeaderRows(state && tableHeaderRows(state) > 0 ? 0 : 1))}
          >
            H
          </Btn>
          <Btn label="Delete table" onClick={() => run(deleteTable)}>
            ✕
          </Btn>
        </div>
      )}
      {image && (
        <div class="tb-group" role="group" aria-label="Picture">
          <input
            class="tb-input"
            aria-label="Picture description"
            placeholder="Describe the picture"
            maxLength={300}
            value={String(image.node.attrs.alt)}
            onChange={(e) => run(setImage({ alt: (e.target as HTMLInputElement).value }))}
          />
          <select
            class="tb-select narrow"
            aria-label="Picture width"
            value={String(image.node.attrs.widthPct)}
            onChange={(e) => run(setImage({ widthPct: Number((e.target as HTMLSelectElement).value) }))}
          >
            {WIDTHS.map((w) => (
              <option key={w} value={String(w)}>
                {w}%
              </option>
            ))}
            {!WIDTHS.includes(Number(image.node.attrs.widthPct)) && (
              <option value={String(image.node.attrs.widthPct)}>{Number(image.node.attrs.widthPct)}%</option>
            )}
          </select>
        </div>
      )}
      {linking && (
        <div class="tb-group" role="group" aria-label="Link">
          <input
            class="tb-input"
            aria-label="Link address"
            placeholder="https://… or mailto:…"
            maxLength={2000}
            value={href}
            onInput={(e) => setHref((e.target as HTMLInputElement).value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                applyLink();
              }
            }}
          />
          <button type="button" class="tb wide" onMouseDown={keep} onClick={applyLink}>
            Link
          </button>
          <button
            type="button"
            class="tb wide"
            onMouseDown={keep}
            onClick={() => {
              run(setLink(null));
              setLinking(false);
            }}
          >
            Remove link
          </button>
        </div>
      )}
    </div>
  );
}
