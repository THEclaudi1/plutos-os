// Tells the host where this surface shows things computer control must never
// touch: every element marked `data-pikko-protected` (an approval card, a
// banner). Rectangles are CSS pixels relative to the surface (rounded
// outward, so a fractional edge is covered), sent as
// `surface_set_protected_rects` once per animation frame after any change,
// and an empty list when none remain. A surface that never reports, or
// reports nonsense, is covered by its whole input region by the host.
//
// Started by bridge.ts after the page's `surface_ready`. A page can only
// make the protected area bigger: this module is the only sender.
import type { Rect } from "../gen/Rect";
import { call } from "./bridge";

/** The attribute that marks a protected element's root. */
export const PROTECTED_ATTR = "data-pikko-protected";

/** The most rectangles sent (the host caps them too). */
const MAX_SENT = 64;
/** A coordinate past this is not believed. */
const LIMIT = 1_000_000;

const started = new Set<string>();

/** Room added on each side of an element that is playing an enter or exit
 * animation. The animations travel at most 8px and scale to 96%, which on a
 * card up to 480px wide is 10px a side: while one runs, its box is smaller
 * or shifted from where it will rest, and a rectangle taken then would leave
 * a strip of the card unprotected. Bigger is the safe way to be wrong; the
 * `animationend` report (below) is exact. */
const MOTION_ROOM = 16;

/** Whether `el` or something around it is playing a finite animation (an
 * enter or exit; the loops that pulse a dot don't move anything). */
function moving(el: Element): boolean {
  return (document.getAnimations?.() ?? []).some((a) => {
    if (a.playState !== "running") return false;
    if (a.effect?.getComputedTiming().iterations === Infinity) return false;
    const target = (a.effect as KeyframeEffect | null)?.target;
    return target != null && (target.contains(el) || el.contains(target));
  });
}

/** One marked element's rectangle, or `undefined` when it has none to send. */
export function rectOf(el: Element): Rect | undefined {
  const b = el.getBoundingClientRect();
  const values = [b.left, b.top, b.right, b.bottom];
  if (!values.every((v) => Number.isFinite(v) && Math.abs(v) < LIMIT)) return undefined;
  const room = moving(el) ? MOTION_ROOM : 0;
  const x = Math.floor(b.left) - room;
  const y = Math.floor(b.top) - room;
  const width = Math.ceil(b.right) + room - x;
  const height = Math.ceil(b.bottom) + room - y;
  if (width <= 0 || height <= 0) return undefined;
  return { x, y, width, height };
}

function collect(): Rect[] {
  const out: Rect[] = [];
  for (const el of document.querySelectorAll(`[${PROTECTED_ATTR}]`)) {
    const r = rectOf(el);
    if (r) out.push(r);
  }
  return out;
}

/**
 * Starts reporting for this page (once per `surface`): a ResizeObserver and
 * a MutationObserver over the marked elements; any change schedules one
 * report on the next frame.
 */
export function startProtectReporter(surface: string): void {
  if (started.has(surface)) return;
  started.add(surface);
  // Test hook: the test page (which exists only in test-hooks builds) can
  // be told to stay silent, to prove the host covers a surface that never
  // reports (PIKKO_TESTPAGE_PROBE=noprotect).
  if (surface === "testpage" && new URLSearchParams(location.search).get("probe") === "noprotect") return;

  let queued = false;
  let last = "";
  const watched = new Set<Element>();

  const send = () => {
    queued = false;
    // Follow the marked elements: new ones are observed, gone ones dropped.
    const now = new Set(document.querySelectorAll(`[${PROTECTED_ATTR}]`));
    for (const el of watched) {
      if (!now.has(el)) {
        resizes.unobserve(el);
        watched.delete(el);
      }
    }
    for (const el of now) {
      if (!watched.has(el)) {
        resizes.observe(el);
        watched.add(el);
      }
    }
    const rects = collect().slice(0, MAX_SENT + 1);
    const key = JSON.stringify(rects);
    if (key === last) return;
    last = key;
    call({ call: "surface_set_protected_rects", args: { rects } }).catch(() => {
      // Not delivered: the next change sends it again.
      last = "";
    });
  };

  const schedule = () => {
    if (queued) return;
    queued = true;
    requestAnimationFrame(send);
  };

  const resizes = new ResizeObserver(schedule);
  new MutationObserver(schedule).observe(document.documentElement, {
    subtree: true,
    childList: true,
    attributes: true,
    characterData: true,
  });
  // A slide-in moves an element without resizing it or touching the DOM.
  for (const type of ["animationend", "transitionend", "animationcancel", "transitioncancel"]) {
    document.addEventListener(type, schedule, true);
  }
  window.addEventListener("resize", schedule);
  document.fonts?.ready.then(schedule, () => undefined);
  // The first report: a surface with nothing protected says so.
  schedule();
}
