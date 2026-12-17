// A stand-in for the shell host, for UI tests only (never bundled into a
// surface). tests/harness.ts bundles this file and installs it before the
// page's own scripts: it plays WebKit's `pikko` message handler, records
// every call the page makes, answers with a canned Reply, and injects host
// events through the page's own window.__pikko.onEvent, as JSON text.
import type { Call } from "../gen/Call";
import type { Envelope } from "../gen/Envelope";
import type { Event } from "../gen/Event";
import type { Reply } from "../gen/Reply";

type CallName = Call["call"];

/** What the mock answers for one kind of call: `ok` (default `true`) or `err`. */
export interface MockReply {
  ok?: unknown;
  err?: string;
  /** Answer only after this many milliseconds (a slow host). */
  delayMs?: number;
}

export interface MockBridge {
  /** Every call's body, in the order the page made them. */
  calls: Call[];
  /** Answers for calls by name; anything not listed gets `{ ok: true }`. */
  replies: Partial<Record<CallName, MockReply>>;
  /** Sends a host event to the page. */
  emit(e: Event): void;
  /** Forgets the calls recorded so far. */
  clear(): void;
}

declare global {
  interface Window {
    __mockBridge?: MockBridge;
  }
}

const mock: MockBridge = {
  calls: [],
  replies: {},
  emit(e: Event) {
    window.__pikko?.onEvent(JSON.stringify(e));
  },
  clear() {
    mock.calls.length = 0;
  },
};

window.__mockBridge = mock;
window.webkit = {
  messageHandlers: {
    pikko: {
      postMessage(message: string): Promise<unknown> {
        // The host decodes the same text; a test sees exactly what was sent.
        const env = JSON.parse(message) as Envelope;
        mock.calls.push(env.body);
        const r = mock.replies[env.body.call];
        const reply: Reply =
          r?.err !== undefined
            ? { id: env.id, ok: null, err: r.err }
            : { id: env.id, ok: r?.ok ?? true, err: null };
        const delay = r?.delayMs ?? 0;
        return delay > 0
          ? new Promise((done) => window.setTimeout(() => done(reply), delay))
          : Promise.resolve(reply);
      },
    },
  },
};
