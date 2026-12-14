// An app page's side of its bridge: calls go to the app host (pikko-app) as
// JSON strings through the one `pikko` message handler and come back as a
// Reply. Same wire as the shell's bridge (bridge.ts), with the app's own
// call types (gen/apps).
import type { AppCall } from "../gen/apps/AppCall";
import type { AppEnvelope } from "../gen/apps/AppEnvelope";
import type { Reply } from "../gen/Reply";

interface PikkoHandler {
  postMessage(message: string): Promise<unknown>;
}

declare global {
  interface Window {
    webkit?: { messageHandlers?: { pikko?: PikkoHandler } };
  }
}

let nextId = 1;

/** True when this page is an editor inside an Office tab: its calls go
 * through the Office page (its parent), which says whose they are. */
export const embedded = window.parent !== window;

/** What an embedded page asks its parent, and what comes back. */
export interface FrameCall {
  pikko: "call";
  id: number;
  body: AppCall;
}
export interface FrameReply {
  pikko: "reply";
  id: number;
  ok: unknown;
  err: string | null;
}

const waiting = new Map<number, { ok(v: unknown): void; fail(e: Error): void }>();

if (embedded) {
  window.addEventListener("message", (ev: MessageEvent) => {
    // Replies are matched by the id this page chose, and only pages of the
    // same app (one origin) can send anything here. The sender is not
    // compared with the parent: a browser names the sender of a message posted
    // from a later promise step as the receiving window itself.
    const m = ev.data as { pikko?: string; id?: number; ok?: unknown; err?: string | null; text?: string } | null;
    if (m?.pikko === "reply" && typeof m.id === "number") {
      const w = waiting.get(m.id);
      if (!w) return;
      waiting.delete(m.id);
      if (m.err !== null && m.err !== undefined) w.fail(new Error(m.err));
      else w.ok(m.ok);
    } else if (m?.pikko === "event" && typeof m.text === "string") {
      window.__pikko?.onEvent(m.text);
    }
  });
}

function nextCallId(): number {
  const id = nextId;
  nextId = nextId >= 0xffffffff ? 1 : nextId + 1;
  return id;
}

/** Asks the host; resolves with the reply's `ok`, rejects with its `err`. */
export async function appCall(c: AppCall): Promise<unknown> {
  if (embedded) {
    const id = nextCallId();
    return new Promise<unknown>((ok, fail) => {
      waiting.set(id, { ok, fail });
      const m: FrameCall = { pikko: "call", id, body: c };
      window.parent.postMessage(m, "*");
    });
  }
  return hostCall(c, undefined);
}

/** The Office page's own way to the host: `tab` says which tab's editor the
 * call is for (the host holds each tab to its one editor), or none for Home's. */
export async function hostCall(c: AppCall, tab: number | undefined): Promise<unknown> {
  const handler = window.webkit?.messageHandlers?.pikko;
  if (!handler) {
    throw new Error("Not running inside Plutos's app host.");
  }
  const envelope: AppEnvelope = tab === undefined ? { id: nextCallId(), body: c } : { id: nextCallId(), body: c, tab };
  const reply = (await handler.postMessage(JSON.stringify(envelope))) as Reply;
  if (reply.err !== null && reply.err !== undefined) {
    throw new Error(reply.err);
  }
  return reply.ok;
}

declare global {
  interface Window {
    __pikko?: { onEvent(e: string): void };
  }
}

const hostListeners = new Set<(event: unknown) => void>();

/** Calls `cb` with each event the host pushes (the event's JSON, parsed and
 * never evaluated); returns a function that stops it. */
export function onHostEvent(cb: (event: unknown) => void): () => void {
  hostListeners.add(cb);
  return () => {
    hostListeners.delete(cb);
  };
}

window.__pikko = {
  onEvent(text: string) {
    let event: unknown;
    try {
      event = JSON.parse(text);
    } catch {
      return;
    }
    for (const cb of [...hostListeners]) cb(event);
  },
};

/** Calls `cb` with the id of each item chosen from this app's menu in the
 * menu bar (`{"event":"menu","data":{"item":…}}`). The id is one the app's
 * own menu model has; the page does what the same key would do, and ignores
 * any id it doesn't know. Returns a function that stops it. */
export function onAppMenu(cb: (item: string) => void): () => void {
  return onHostEvent((e) => {
    const ev = e as { event?: unknown; data?: { item?: unknown } } | null;
    if (ev?.event === "menu" && typeof ev.data?.item === "string") cb(ev.data.item);
  });
}
