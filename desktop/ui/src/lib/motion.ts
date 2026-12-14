// Open and close for a surface the host shows and hides (a panel: the
// command bar, control centre, history, wallpaper picker, Apps grid). The
// page's CSS plays its enter under <html data-motion="enter"> and its exit
// under data-motion="exit" (tokens.css has the animations); this module is
// what sets that attribute.
//
// - Enter: when the page is first drawn while it is on screen, and each time
//   it becomes visible again (a panel is hidden, not destroyed: it comes
//   back with its page as it was, so nothing remounts to start an
//   animation). The attribute is dropped, a frame of style is forced, and it
//   is set again, which starts the animations afresh.
// - Exit: the host asks for it (`window.__pikkoMotion("exit")`, through the
//   same call-function API as events) just before it hides the window, and
//   waits EXIT_MS (desktop/shell/src/host/mod.rs) so the exit has played. A
//   window the host hides without asking (a lost screen) simply goes.
// - A page that never calls startMotion has no data-motion, and none of its
//   enter or exit rules match: it shows and hides as before.
//
// Safe if any part is missing: an enter that never plays leaves the surface
// drawn at rest; the host's enter on show (`__pikkoMotion("enter")`) also
// clears a stale "exit", so a window shown again is never left invisible.

type State = "enter" | "exit";

declare global {
  interface Window {
    __pikkoMotion?: (state: State) => void;
  }
}

/** An enter within this long of the last one is the same open, seen twice
 * (the host's call and the page becoming visible). */
const SAME_OPEN_MS = 150;

let lastEnter = -Infinity;

function set(state: State) {
  const root = document.documentElement;
  if (state === "enter") {
    const now = performance.now();
    if (root.dataset["motion"] === "enter" && now - lastEnter < SAME_OPEN_MS) return;
    lastEnter = now;
    delete root.dataset["motion"];
    // Style must be recalculated with the attribute gone, or setting it
    // again is no change and nothing restarts.
    void getComputedStyle(root).animationName;
    void root.offsetWidth;
  }
  root.dataset["motion"] = state;
}

/** Makes this page play its enter and exit. Call once, at start-up. */
export function startMotion() {
  window.__pikkoMotion = set;
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") set("enter");
  });
  if (document.visibilityState === "visible") set("enter");
}

/** Whether motion is reduced, by the Pikko setting or the system's. */
export function reducedMotion(): boolean {
  return (
    document.documentElement.hasAttribute("data-reduce-motion") ||
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

/** A duration token (`--dur-fast`) in milliseconds, for the few things that
 * are driven from script (the Web Animations API takes numbers). */
export function millis(token: string): number {
  const v = getComputedStyle(document.documentElement).getPropertyValue(token).trim();
  const n = Number.parseFloat(v);
  return Number.isFinite(n) ? (v.endsWith("ms") ? n : n * 1000) : 0;
}

/** An easing token (`--ease-standard`) as a string for the same. */
export function easing(token: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(token).trim() || "ease";
}
