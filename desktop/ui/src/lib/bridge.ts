// The page's side of the bridge. Calls go to the host as JSON strings through
// the one `pikko` message handler and come back as a Reply. Events arrive
// through window.__pikko.onEvent(e), called by the host with `e` as data: the
// event's JSON text (WebKit's call-function arguments can't carry booleans,
// arrays or null), parsed here, never evaluated.
import type { Call } from "../gen/Call";
import type { Envelope } from "../gen/Envelope";
import type { Event } from "../gen/Event";
import type { Reply } from "../gen/Reply";
import { startProtectReporter } from "./protect";
import { applyA11y } from "./a11y";

interface PikkoHandler {
  postMessage(message: string): Promise<unknown>;
}

declare global {
  interface Window {
    webkit?: { messageHandlers?: { pikko?: PikkoHandler } };
    __pikko?: { onEvent(e: string): void };
  }
}

type EventName = Event["event"];
/** An event's data; `undefined` for an event that carries none. */
type EventData<K extends EventName> = Extract<Event, { event: K }> extends { data: infer D } ? D : undefined;

let nextId = 1;
const listeners = new Map<EventName, Set<(data: never) => void>>();

/** Asks the host; resolves with the reply's `ok`, rejects with its `err`. */
export async function call<C extends Call>(c: C): Promise<unknown> {
  const handler = window.webkit?.messageHandlers?.pikko;
  if (!handler) {
    throw new Error("Not running inside Plutos's shell.");
  }
  const envelope: Envelope = { id: nextId, body: c };
  nextId = nextId >= 0xffffffff ? 1 : nextId + 1;
  const reply = (await handler.postMessage(JSON.stringify(envelope))) as Reply;
  if (reply.err !== null && reply.err !== undefined) {
    throw new Error(reply.err);
  }
  if (c.call === "surface_ready") {
    // The surface is on screen: from here it says where its protected
    // elements are (the surface is named by the folder the page lives in).
    startProtectReporter(location.pathname.split("/").find((p) => p !== "") ?? "page");
  }
  return reply.ok;
}

/** Calls `cb` with each event's data; returns a function that stops it. */
export function on<K extends EventName>(event: K, cb: (data: EventData<K>) => void): () => void {
  let set = listeners.get(event);
  if (!set) {
    set = new Set();
    listeners.set(event, set);
  }
  const fn = cb as (data: never) => void;
  set.add(fn);
  return () => {
    set.delete(fn);
  };
}

window.__pikko = {
  onEvent(text: string) {
    let e: Event;
    try {
      e = JSON.parse(text) as Event;
    } catch {
      return;
    }
    for (const cb of listeners.get(e.event) ?? []) {
      (cb as (data: unknown) => void)((e as { data?: unknown }).data);
    }
  },
};

// Every surface follows the desktop's accessibility settings (Task 31).
on("a11y", applyA11y);
