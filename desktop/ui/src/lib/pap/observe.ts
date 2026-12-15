// The provider: while observed, it sends one snapshot, then per animation
// frame a diff of what changed (a MutationObserver plus input, focus, scroll
// and selection events mark the tree dirty). Text values change through
// text_delta frames, never by resending the value. While not observed it
// listens to nothing and builds nothing.
import { TreeBuilder, type FullNode, type Tree } from "./nodes";
import { deltaFrames, frameBytes, longLimit, splitSnapshot, type OutFrame } from "./parts";
import { jsonStringBytes, textDelta } from "./text";
import { MAX_PART_BYTES, MAX_PART_NODES, type PapPageFrame, type PapPageNode, type PapValueJson } from "./types";

export interface ProviderOptions {
  /** Takes each frame, in order (the host's carrier). */
  send(f: PapPageFrame): void;
  /** The surface's root element (default: <body>). */
  root?: Element;
  /** Frame limits, at most PAP's (64 KiB as JSON, 2,000 nodes). */
  maxPartBytes?: number;
  maxPartNodes?: number;
  /** Lists, grids and tables with more rows send only the visible ones. */
  viewportRows?: number;
}

export interface Provider {
  /** Stops for good (the page is going away). */
  stop(): void;
  /** The host says whether anyone observes the surface. On: a snapshot, then
   * diffs. Off: nothing is built, and ids start afresh next time. */
  observed(on: boolean): void;
  /** Sends a fresh snapshot (a resync), if observed. */
  snapshot(): void;
  /** The app is busy (a load, a save) or idle again. */
  settle(busy: boolean): void;
}

/** A list, grid or table past this many rows is sent viewport-only. */
export const VIEWPORT_ROWS = 200;
/** The tree stops growing here, whatever the DOM holds. */
const MAX_TREE_NODES = 50_000;
const MAX_DEPTH = 256;
/** A diff is sent within this long even when animation frames stop (a
 * hidden surface). */
const FALLBACK_MS = 250;
const EVENTS = ["input", "change", "focusin", "focusout", "scroll", "selectionchange", "toggle"];

export function startProvider(opts: ProviderOptions): Provider {
  return new WebProvider(opts);
}

const clamp = (n: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, Math.floor(n)));

class WebProvider implements Provider {
  private seq = 0;
  private on = false;
  private stopped = false;
  private busy = false;
  private last: Tree | null = null;
  private due = false;
  private raf = 0;
  private timer = 0;
  private mo: MutationObserver | null = null;
  private readonly builder = new TreeBuilder();
  private readonly root: Element;
  private readonly maxBytes: number;
  private readonly maxNodes: number;
  private readonly viewportRows: number;

  constructor(private readonly opts: ProviderOptions) {
    this.root = opts.root ?? document.body;
    this.maxBytes = clamp(opts.maxPartBytes ?? MAX_PART_BYTES, 8 * 1024, MAX_PART_BYTES);
    this.maxNodes = clamp(opts.maxPartNodes ?? MAX_PART_NODES, 1, MAX_PART_NODES);
    this.viewportRows = Math.max(0, opts.viewportRows ?? VIEWPORT_ROWS);
  }

  observed(on: boolean) {
    if (this.stopped || on === this.on) return;
    this.on = on;
    if (on) {
      this.listen();
      this.snapshot();
      if (this.busy) this.emit({ kind: "settle", busy: true });
    } else {
      this.unlisten();
      this.cancel();
      this.last = null;
      this.builder.forgetAll();
    }
  }

  snapshot() {
    if (!this.on) return;
    this.cancel();
    const next = this.build();
    if (!next) return;
    this.retire(next);
    this.sendSnapshot(next);
    this.last = next;
  }

  settle(busy: boolean) {
    if (this.stopped) return;
    this.busy = busy;
    if (this.on) this.emit({ kind: "settle", busy });
  }

  stop() {
    this.observed(false);
    this.stopped = true;
  }

  private readonly schedule = () => {
    if (!this.on || this.due) return;
    this.due = true;
    this.raf = requestAnimationFrame(this.flush);
    this.timer = window.setTimeout(this.flush, FALLBACK_MS);
  };

  private cancel() {
    if (!this.due) return;
    this.due = false;
    cancelAnimationFrame(this.raf);
    clearTimeout(this.timer);
  }

  private readonly flush = () => {
    this.cancel();
    if (!this.on) return;
    const next = this.build();
    if (!next) return;
    const prev = this.last;
    const frames = prev ? this.diff(prev, next) : null;
    this.retire(next);
    if (frames === null) this.sendSnapshot(next);
    else for (const f of frames) this.emit(f);
    this.last = next;
  };

  private listen() {
    this.mo = new MutationObserver(this.schedule);
    this.mo.observe(this.root, { subtree: true, childList: true, attributes: true, characterData: true });
    const doc = this.root.ownerDocument;
    for (const e of EVENTS) doc.addEventListener(e, this.schedule, { capture: true, passive: true });
    window.addEventListener("resize", this.schedule, { passive: true });
  }

  private unlisten() {
    this.mo?.disconnect();
    this.mo = null;
    const doc = this.root.ownerDocument;
    for (const e of EVENTS) doc.removeEventListener(e, this.schedule, { capture: true });
    window.removeEventListener("resize", this.schedule);
  }

  private build(): Tree | null {
    try {
      return this.builder.build(this.root, {
        viewportRows: this.viewportRows,
        maxNodes: MAX_TREE_NODES,
        maxDepth: MAX_DEPTH,
      });
    } catch (e) {
      // A bug here must not break the app; the next change tries again.
      console.error("pap: could not read the page", e);
      return null;
    }
  }

  /** Elements that left the tree give up their ids for good. */
  private retire(next: Tree) {
    if (!this.last) return;
    for (const [id, el] of this.last.els) if (!next.byId.has(id)) this.builder.retire(el);
  }

  private emit(f: OutFrame) {
    this.opts.send({ seq: ++this.seq, ...f } as PapPageFrame);
  }

  private sendSnapshot(t: Tree) {
    const frames = splitSnapshot({ root: t.root, nodes: t.order.map(wire), focus: t.focus }, this.maxBytes, this.maxNodes);
    for (const f of frames) this.emit(f);
  }

  /** The frames that take the consumer from `prev` to `next`, or null when
   * a snapshot must be sent instead (too big for one diff, or a node moved
   * out of a removed subtree, which would take it along). */
  private diff(prev: Tree, next: Tree): OutFrame[] | null {
    const gone = new Set<number>();
    for (const id of prev.byId.keys()) if (!next.byId.has(id)) gone.add(id);
    for (const n of next.order) {
      const p = prev.parent.get(n.id);
      if (p !== undefined && gone.has(p)) return null;
    }
    // Removing a node removes its subtree: only the tops are sent.
    const removed = [...gone].filter((id) => !gone.has(prev.parent.get(id) ?? 0));
    const limit = longLimit(this.maxBytes);
    const before: OutFrame[] = [];
    const after: OutFrame[] = [];
    const upserts: PapPageNode[] = [];
    for (const n of next.order) {
      const o = prev.byId.get(n.id);
      if (!o) {
        const w = wire(n);
        const text = n.value?.text;
        if (text !== undefined && jsonStringBytes(text) > limit) {
          w.value = { text: "" };
          after.push(...deltaFrames(n.id, 0, 0, text, this.maxBytes));
        }
        upserts.push(w);
        continue;
      }
      const u = changes(o, n);
      const ov = o.value?.text;
      const nv = n.value?.text;
      if (!sameValue(o.value, n.value)) {
        if (ov !== undefined && nv !== undefined) {
          const e = textDelta(ov, nv)!;
          before.push(...deltaFrames(n.id, e.start, e.deleteLen, e.insert, this.maxBytes));
        } else if (nv !== undefined && jsonStringBytes(nv) > limit) {
          u.value = { text: "" };
          after.push(...deltaFrames(n.id, 0, 0, nv, this.maxBytes));
        } else {
          u.value = n.value ?? {};
        }
      }
      if (Object.keys(u).length > 1) upserts.push(u);
    }
    const focus = next.focus !== prev.focus ? next.focus : undefined;
    const out: OutFrame[] = [...before];
    if (upserts.length || removed.length || focus !== undefined) {
      const d: OutFrame = { kind: "diff", upserts, removed };
      if (focus !== undefined) d.focus = focus;
      if (upserts.length > this.maxNodes || frameBytes(d) > this.maxBytes) return null;
      out.push(d);
    }
    out.push(...after);
    return out;
  }
}

/** A node as a snapshot sends it: every field not at its default. */
function wire(n: FullNode): PapPageNode {
  const w: PapPageNode = { id: n.id };
  if (n.key) w.key = n.key;
  w.role = n.role;
  if (n.roleRaw) w.roleRaw = n.roleRaw;
  if (n.name) w.name = n.name;
  if (n.description) w.description = n.description;
  if (n.value) w.value = n.value;
  if (n.states) w.states = n.states;
  if (n.bounds.x || n.bounds.y || n.bounds.w || n.bounds.h) w.bounds = n.bounds;
  if (n.children.length) w.children = n.children;
  if (n.actions.length) w.actions = n.actions;
  if (n.relations.length) w.relations = n.relations;
  if (n.text) w.text = n.text;
  if (n.rowCount) w.rowCount = n.rowCount;
  return w;
}

/** The fields of `n` that differ from `o` (value aside), defaults sent as
 * "", 0, [], {} or a zero rect: an upsert has no other way to unset. */
function changes(o: FullNode, n: FullNode): PapPageNode {
  const u: PapPageNode = { id: n.id };
  if (o.key !== n.key) u.key = n.key;
  if (o.role !== n.role) u.role = n.role;
  if (o.roleRaw !== n.roleRaw) u.roleRaw = n.roleRaw;
  if (o.name !== n.name) u.name = n.name;
  if (o.description !== n.description) u.description = n.description;
  if (o.states !== n.states) u.states = n.states;
  const ob = o.bounds;
  const nb = n.bounds;
  if (ob.x !== nb.x || ob.y !== nb.y || ob.w !== nb.w || ob.h !== nb.h) u.bounds = nb;
  if (!sameList(o.children, n.children)) u.children = n.children;
  if (!sameList(o.actions, n.actions)) u.actions = n.actions;
  if (JSON.stringify(o.relations) !== JSON.stringify(n.relations)) u.relations = n.relations;
  if (JSON.stringify(o.text) !== JSON.stringify(n.text)) u.text = n.text ?? {};
  if (o.rowCount !== n.rowCount) u.rowCount = n.rowCount;
  return u;
}

function sameList(a: number[], b: number[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}

function sameValue(a: PapValueJson | undefined, b: PapValueJson | undefined): boolean {
  return a?.text === b?.text && a?.number === b?.number;
}
