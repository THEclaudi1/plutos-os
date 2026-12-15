// Frames within PAP's limits: a snapshot in parts of at most maxBytes (as
// JSON) and maxNodes nodes, long values as text deltas inside the part
// sequence, and an edit cut into text_delta frames. Mirrors pap-schema's
// split_snapshot (core/pap-schema/src/parts.rs) for the page's JSON.
import { cpLength, jsonStringBytes, splitText, utf8Bytes } from "./text";
import {
  LONG_VALUE_BYTES,
  type ActionDescriptorJson,
  type PapPageFrame,
  type PapPageNode,
  type PapSnapshotFrame,
} from "./types";

/** A frame before it gets its seq. */
export type Unsent<F> = F extends unknown ? Omit<F, "seq"> : never;
export type OutFrame = Unsent<PapPageFrame>;

/** The widest seq a frame can get (2^53 - 1). */
const WIDEST_SEQ = Number.MAX_SAFE_INTEGER;
const WIDEST_U32 = 0xffff_ffff;

/** UTF-8 bytes of the frame as sent, with the widest seq. */
export function frameBytes(f: OutFrame): number {
  return utf8Bytes(JSON.stringify({ seq: WIDEST_SEQ, ...f }));
}

const nodeBytes = (n: PapPageNode) => utf8Bytes(JSON.stringify(n));

/** Values longer than this (as JSON) go as text deltas in frames of
 * `maxBytes`. */
export function longLimit(maxBytes: number): number {
  return Math.min(LONG_VALUE_BYTES, Math.floor(maxBytes / 2));
}

/** text_delta frames that delete `deleteLen` code points at `start` and
 * insert `insert` there, each at most `maxBytes` as JSON. */
export function deltaFrames(node: number, start: number, deleteLen: number, insert: string, maxBytes: number): OutFrame[] {
  const room = frameBytes({ kind: "text_delta", node, start: WIDEST_U32, deleteLen: WIDEST_U32, insert: "" }) - 2;
  const pieces = insert === "" ? [""] : splitText(insert, maxBytes - room);
  const out: OutFrame[] = [];
  let at = start;
  pieces.forEach((p, i) => {
    out.push({ kind: "text_delta", node, start: at, deleteLen: i === 0 ? deleteLen : 0, insert: p });
    at += cpLength(p);
  });
  return out;
}

export interface SnapshotInput {
  root: number;
  /** Parents before children. */
  nodes: PapPageNode[];
  focus: number;
  actions?: ActionDescriptorJson[];
  documents?: string[];
}

/**
 * Splits a snapshot into frames: snapshot parts (every one with `root`, all
 * but the last with `more: true`), each at most `maxBytes` as JSON and
 * `maxNodes` nodes. A text value over longLimit is sent "" on its node and
 * follows as text_delta inserts after the node parts; the last frame is then
 * an empty snapshot part with `more: false`. A node too big for a part alone
 * (a list of tens of thousands of children) loses its relations and
 * description, then the end of its children, with rowCount set to the
 * original count; the cut children's subtrees are left out.
 */
export function splitSnapshot(s: SnapshotInput, maxBytes: number, maxNodes: number): OutFrame[] {
  const limit = longLimit(maxBytes);
  let long: [number, string][] = [];
  let nodes = s.nodes.map((n) => {
    const text = n.value?.text;
    if (text === undefined || jsonStringBytes(text) <= limit) return n;
    long.push([n.id, text]);
    return { ...n, value: { text: "" } };
  });

  // Every part is costed as the widest it can be.
  const skeleton = frameBytes({
    kind: "snapshot",
    root: s.root,
    nodes: [],
    focus: s.focus || WIDEST_SEQ,
    more: false,
    actions: [],
    documents: [],
  });
  const budget = maxBytes - skeleton - 1;
  const cut = new Set<number>();
  nodes = nodes.map((n) => fit(n, budget, cut));
  if (cut.size) {
    const gone = subtrees(nodes, cut);
    nodes = nodes.filter((n) => !gone.has(n.id));
    long = long.filter(([id]) => !gone.has(id));
  }

  const out: OutFrame[] = [];
  const part = (): Unsent<PapSnapshotFrame> => ({ kind: "snapshot", root: s.root, nodes: [], more: true });
  let cur = part();
  let size = skeleton;
  let items = 0;
  const room = (bytes: number, isNode: boolean) => {
    const full = size + bytes + 1 > maxBytes || (isNode && cur.nodes.length >= maxNodes);
    if (full && items > 0) {
      out.push(cur);
      cur = part();
      size = skeleton;
      items = 0;
    }
    size += bytes + 1;
    items++;
  };
  for (const n of nodes) {
    room(nodeBytes(n), true);
    cur.nodes.push(n);
  }
  for (const a of s.actions ?? []) {
    const b = utf8Bytes(JSON.stringify(a));
    if (b > budget) continue;
    room(b, false);
    (cur.actions ??= []).push(a);
  }
  for (const d of s.documents ?? []) {
    const b = jsonStringBytes(d);
    if (b > budget) continue;
    room(b, false);
    (cur.documents ??= []).push(d);
  }
  if (long.length) {
    out.push(cur);
    for (const [id, text] of long) out.push(...deltaFrames(id, 0, 0, text, maxBytes));
    cur = part();
  }
  cur.more = false;
  if (s.focus) cur.focus = s.focus;
  out.push(cur);
  return out;
}

/** `n`, cut to at most `budget` bytes as JSON; ids of cut children go to
 * `cut`. */
function fit(n: PapPageNode, budget: number, cut: Set<number>): PapPageNode {
  let size = nodeBytes(n);
  if (size <= budget) return n;
  const m: PapPageNode = { ...n };
  if (m.text?.lineStarts) m.text = { ...m.text, lineStarts: undefined };
  for (const field of ["relations", "description"] as const) {
    if (size <= budget) break;
    delete m[field];
    size = nodeBytes(m);
  }
  const kids = m.children ?? [];
  if (size > budget && kids.length) {
    // Room for rowCount too.
    const over = size - budget + 24;
    let keep = kids.length;
    let saved = 0;
    while (keep > 0 && saved < over) saved += String(kids[--keep]).length + 1;
    m.children = kids.slice(0, keep);
    for (const id of kids.slice(keep)) cut.add(id);
    m.rowCount ||= kids.length;
    size = nodeBytes(m);
  }
  if (size > budget) {
    // Nothing else is this big; keep what places the node.
    const { id, role, states, bounds, children, rowCount } = m;
    return { id, role, states, bounds, children, rowCount };
  }
  return m;
}

/** The ids under (and of) `tops`. */
function subtrees(nodes: PapPageNode[], tops: Set<number>): Set<number> {
  const kids = new Map(nodes.map((n) => [n.id, n.children ?? []]));
  const gone = new Set<number>();
  const stack = [...tops];
  while (stack.length) {
    const id = stack.pop()!;
    if (gone.has(id)) continue;
    gone.add(id);
    for (const k of kids.get(id) ?? []) stack.push(k);
  }
  return gone;
}
