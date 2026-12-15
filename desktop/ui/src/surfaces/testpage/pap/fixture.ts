// The PAP provider's fixture pages (test page, test-hooks builds only):
// ?probe=pap&fixture=<name> builds one of the pages below in a section of its
// own, starts the provider on that section with every frame pushed to
// window.__papFrames, and observes at once unless &observe=0. Used by
// tests/pap-provider.spec.ts.
import { startProvider, type Provider } from "../../../lib/pap";
import type { PapPageFrame } from "../../../lib/pap/types";

declare global {
  interface Window {
    __papFrames?: PapPageFrame[];
    __papProvider?: Provider;
    /** The text a fixture's long field holds, for the test to compare. */
    __papExpected?: string;
  }
}

const TAMIL = "வணக்கம்";
const EMOJI = "😀";

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs: Record<string, string> = {},
  text?: string,
): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  if (text !== undefined) e.textContent = text;
  return e;
}

/** UTF-8 bytes of `s`. */
function bytes(s: string): number {
  return new TextEncoder().encode(s).length;
}

const fixtures: Record<string, (host: HTMLElement) => void> = {
  basic(host) {
    host.append(el("h1", {}, "Practice"));
    host.append(el("button", { "data-pap-key": "save" }, "Save"));
    const pw = el("input", { type: "password", "aria-label": "Password", "data-pap-key": "password" });
    pw.value = "hunter2-secret";
    host.append(pw);
    host.append(el("textarea", { "aria-label": "Notes", "data-pap-key": "notes" }));
    host.append(el("a", { href: "#help" }, "Help"));
  },
  // A 10 kB textarea, in Tamil, emoji and English.
  typing(host) {
    const lines: string[] = [];
    let n = 0;
    while (bytes(lines.join("\n")) < 10_000) lines.push(`${TAMIL} ${EMOJI} practice line ${++n}`);
    const t = el("textarea", { "aria-label": "Essay", "data-pap-key": "essay" });
    t.value = lines.join("\n");
    Object.assign(t.style, { width: "600px", height: "300px" });
    host.append(t);
    window.__papExpected = t.value;
  },
  // A 300 kB editable document, one paragraph per line (as ProseMirror
  // draws one).
  longdoc(host) {
    const doc = el("div", {
      contenteditable: "true",
      role: "textbox",
      "aria-multiline": "true",
      "aria-label": "Essay",
      "data-pap-key": "doc",
    });
    doc.classList.add("ProseMirror");
    const lines: string[] = [];
    let size = 0;
    for (let i = 1; size < 300_000; i++) {
      const line = `${TAMIL} ${EMOJI} paragraph ${i}: lorem ipsum dolor sit amet, consectetur adipiscing elit.`;
      lines.push(line);
      size += bytes(line) + 1;
      doc.append(el("p", {}, line));
    }
    host.append(doc);
    window.__papExpected = lines.join("\n");
  },
  many(host) {
    const box = el("div", {});
    for (let i = 1; i <= 5000; i++) box.append(el("button", {}, `Item ${i}`));
    host.append(box);
  },
  // A 5,000-row grid that shows about 16 rows at a time.
  grid(host) {
    const grid = el("div", { role: "grid", "aria-label": "Marks", "data-pap-key": "marks" });
    Object.assign(grid.style, { height: "400px", width: "600px", overflow: "auto" });
    for (let i = 1; i <= 5000; i++) {
      const row = el("div", { role: "row" });
      Object.assign(row.style, { display: "flex", height: "24px" });
      row.append(el("div", { role: "gridcell" }, `Row ${i}`));
      row.append(el("div", { role: "gridcell" }, `A${i}`));
      row.append(el("div", { role: "gridcell" }, `B${i}`));
      grid.append(row);
    }
    host.append(grid);
  },
};

/** Builds fixture `name` and starts the provider on it. */
export function mountPapFixture(name: string, observe: boolean): void {
  const host = el("section", { "aria-label": "PAP fixture" });
  Object.assign(host.style, {
    position: "fixed",
    inset: "0",
    overflow: "auto",
    zIndex: "1",
    padding: "16px",
    background: "#fff",
    color: "#000",
  });
  (fixtures[name] ?? fixtures.basic!)(host);
  document.body.append(host);
  const frames: PapPageFrame[] = [];
  window.__papFrames = frames;
  window.__papProvider = startProvider({ root: host, send: (f) => frames.push(f) });
  if (observe) window.__papProvider.observed(true);
}
