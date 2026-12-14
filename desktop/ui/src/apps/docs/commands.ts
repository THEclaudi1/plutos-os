// The editor's plugins and commands. Everything works from the keyboard
// alone: the keymap below, plus the toolbar's buttons (Toolbar.tsx) that run
// the same commands.
import { baseKeymap, setBlockType, toggleMark } from "prosemirror-commands";
import { history, redo, undo } from "prosemirror-history";
import { keymap } from "prosemirror-keymap";
import type { MarkType, Node as PMNode, NodeType } from "prosemirror-model";
import { liftListItem, splitListItem, wrapInList } from "prosemirror-schema-list";
import { type Command, EditorState, NodeSelection, Plugin, TextSelection, type Transaction } from "prosemirror-state";
import { goToNextCell, isInTable, tableEditing } from "prosemirror-tables";
import { type Align, safeLink, schema } from "./schema";

const n = schema.nodes;
const m = schema.marks;

export const markActive = (state: EditorState, type: MarkType): boolean => {
  const { from, $from, to, empty } = state.selection;
  return empty ? Boolean(type.isInSet(state.storedMarks ?? $from.marks())) : state.doc.rangeHasMark(from, to, type);
};

/** The value of mark `type`'s attribute `attr` at the start of the selection, or null. */
export const markAttr = (state: EditorState, type: MarkType, attr: string): unknown => {
  const { $from, from, to, empty } = state.selection;
  if (empty) return (type.isInSet(state.storedMarks ?? $from.marks()))?.attrs[attr] ?? null;
  let found: unknown = null;
  state.doc.nodesBetween(from, to, (node) => {
    if (found === null) found = type.isInSet(node.marks)?.attrs[attr] ?? null;
  });
  return found;
};

// ---------------------------------------------------------------- blocks

/** "paragraph", "heading1".."heading3", or "other" (a list, a table…) at the cursor. */
export function blockKind(state: EditorState): string {
  const parent = state.selection.$from.parent;
  if (parent.type === n.heading) return `heading${Number(parent.attrs.level)}`;
  if (parent.type === n.paragraph) return inList(state) || isInTable(state) ? "other" : "paragraph";
  return "other";
}

export const setParagraph: Command = setBlockType(n.paragraph!);
export const setHeading = (level: 1 | 2 | 3): Command => setBlockType(n.heading!, { level });

export function setAlign(align: Align): Command {
  return (state, dispatch) => {
    const { from, to } = state.selection;
    const tr = state.tr;
    let any = false;
    state.doc.nodesBetween(from, to, (node, pos) => {
      if (node.type === n.paragraph && node.attrs.align !== align) {
        tr.setNodeMarkup(pos, undefined, { ...node.attrs, align });
        any = true;
      }
    });
    if (any && dispatch) dispatch(tr.scrollIntoView());
    return any;
  };
}

export const currentAlign = (state: EditorState): Align => {
  const p = state.selection.$from.parent;
  return p.type === n.paragraph ? (p.attrs.align as Align) : "Left";
};

/** The list (and its position) the cursor is inside, if any. */
function listAround(state: EditorState): { node: PMNode; pos: number } | null {
  const { $from } = state.selection;
  for (let d = $from.depth; d > 0; d--) {
    const node = $from.node(d);
    if (node.type === n.bullet_list || node.type === n.ordered_list) return { node, pos: $from.before(d) };
  }
  return null;
}

export const inList = (state: EditorState): NodeType | null => listAround(state)?.node.type ?? null;

/** Makes the paragraphs a list of `type`, takes them out of it when already one, or switches the kind. */
export function toggleList(type: NodeType): Command {
  return (state, dispatch) => {
    const around = listAround(state);
    if (!around) return wrapInList(type)(state, dispatch);
    if (around.node.type === type) return liftListItem(n.list_item!)(state, dispatch);
    if (dispatch) dispatch(state.tr.setNodeMarkup(around.pos, type).scrollIntoView());
    return true;
  };
}

// ---------------------------------------------------------------- marks

/** Sets mark `type` with `attrs` on the selection (at the cursor: on what is typed next); `null` clears it. */
export function setMark(type: MarkType, attrs: Record<string, unknown> | null): Command {
  return (state, dispatch) => {
    if (!dispatch) return true;
    const tr = state.tr;
    const { empty, ranges } = state.selection;
    if (empty) {
      if (attrs) tr.addStoredMark(type.create(attrs));
      else tr.removeStoredMark(type);
    } else {
      for (const { $from: a, $to: b } of ranges) {
        if (attrs) tr.addMark(a.pos, b.pos, type.create(attrs));
        else tr.removeMark(a.pos, b.pos, type);
      }
    }
    dispatch(tr.scrollIntoView());
    return true;
  };
}

/** Links the selection to `href`; with nothing selected the address itself is inserted as the link. */
export function setLink(href: string | null): Command {
  return (state, dispatch) => {
    if (href === null) return setMark(m.link!, null)(state, dispatch);
    if (!safeLink(href)) return false;
    if (state.selection.empty) {
      if (dispatch) {
        const text = schema.text(href, [m.link!.create({ href })]);
        dispatch(state.tr.replaceSelectionWith(text, false).scrollIntoView());
      }
      return true;
    }
    return setMark(m.link!, { href })(state, dispatch);
  };
}

/** What to link to when the person types `typed`: https is added to a bare address; anything else but mailto is refused. */
export function linkFrom(typed: string): string | null {
  const t = typed.trim();
  if (t === "") return null;
  const href = /^[a-z][a-z0-9+.-]*:/i.test(t) ? t : `https://${t}`;
  return safeLink(href) ? href : null;
}

// ---------------------------------------------------------------- inserts

const emptyParagraph = (): PMNode => n.paragraph!.create();

export function insertTable(rows = 3, cols = 3): Command {
  return (state, dispatch) => {
    if (isInTable(state)) return false;
    if (dispatch) {
      const row = () => n.table_row!.create(null, Array.from({ length: cols }, () => n.table_cell!.create(null, emptyParagraph())));
      const table = n.table!.create({ headerRows: 1 }, Array.from({ length: rows }, row));
      const tr = state.tr.replaceSelectionWith(table);
      // The cursor goes into the first cell.
      let first = -1;
      tr.doc.descendants((node, pos) => {
        if (first < 0 && node === table) first = pos;
        return first < 0;
      });
      if (first >= 0) tr.setSelection(TextSelection.near(tr.doc.resolve(first + 3)));
      dispatch(tr.scrollIntoView());
    }
    return true;
  };
}

export function setHeaderRows(count: number): Command {
  return (state, dispatch) => {
    const { $from } = state.selection;
    for (let d = $from.depth; d > 0; d--) {
      if ($from.node(d).type === n.table) {
        if (dispatch) dispatch(state.tr.setNodeMarkup($from.before(d), undefined, { headerRows: count }));
        return true;
      }
    }
    return false;
  };
}

export const tableHeaderRows = (state: EditorState): number => {
  const { $from } = state.selection;
  for (let d = $from.depth; d > 0; d--) {
    if ($from.node(d).type === n.table) return Number($from.node(d).attrs.headerRows);
  }
  return 0;
};

export function insertPageBreak(): Command {
  return (state, dispatch) => {
    if (dispatch) dispatch(state.tr.replaceSelectionWith(n.page_break!.create()).scrollIntoView());
    return true;
  };
}

export function insertImage(asset: string, alt: string): Command {
  return (state, dispatch) => {
    if (dispatch) dispatch(state.tr.replaceSelectionWith(n.image!.create({ asset, alt, widthPct: 100 })).scrollIntoView());
    return true;
  };
}

/** The picture selected, if one is. */
export function selectedImage(state: EditorState): { pos: number; node: PMNode } | null {
  const sel = state.selection;
  return sel instanceof NodeSelection && sel.node.type === n.image ? { pos: sel.from, node: sel.node } : null;
}

export function setImage(attrs: { alt?: string; widthPct?: number }): Command {
  return (state, dispatch) => {
    const img = selectedImage(state);
    if (!img) return false;
    if (dispatch) {
      const tr = state.tr.setNodeMarkup(img.pos, undefined, { ...img.node.attrs, ...attrs });
      dispatch(tr.setSelection(NodeSelection.create(tr.doc, img.pos)));
    }
    return true;
  };
}

// ---------------------------------------------------------------- plugins

/** After a table, picture or page break at the very end there is always a paragraph to type in. */
const trailingParagraph = new Plugin({
  appendTransaction(trs, _old, state): Transaction | null {
    if (!trs.some((t) => t.docChanged)) return null;
    const last = state.doc.lastChild;
    if (!last || (last.type !== n.table && last.type !== n.image && last.type !== n.page_break)) return null;
    return state.tr.insert(state.doc.content.size, emptyParagraph());
  },
});

export function plugins(onEscape: () => void): Plugin[] {
  const escape: Command = () => {
    onEscape();
    return true;
  };
  return [
    history(),
    keymap({
      "Mod-z": undo,
      "Mod-y": redo,
      "Shift-Mod-z": redo,
      "Mod-b": toggleMark(m.strong!),
      "Mod-i": toggleMark(m.em!),
      "Mod-u": toggleMark(m.underline!),
      "Shift-Mod-8": toggleList(n.bullet_list!),
      "Shift-Mod-7": toggleList(n.ordered_list!),
      "Mod-Alt-0": setParagraph,
      "Mod-Alt-1": setHeading(1),
      "Mod-Alt-2": setHeading(2),
      "Mod-Alt-3": setHeading(3),
      "Shift-Mod-t": insertTable(),
      Enter: splitListItem(n.list_item!),
      // Tab moves between cells inside a table; anywhere else it leaves the
      // editor, so the keyboard is never trapped.
      Tab: goToNextCell(1),
      "Shift-Tab": goToNextCell(-1),
      // Esc hands the keyboard to the toolbar.
      Escape: escape,
    }),
    keymap(baseKeymap),
    tableEditing(),
    trailingParagraph,
  ];
}

