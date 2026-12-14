// A stand-in for the app host (pikko-app), for UI tests only (never bundled
// into an app page). tests/harness.ts bundles this file and installs it before
// the page's own scripts: it plays WebKit's `pikko` message handler, records
// every call the page makes, and answers the Calculator's calls the way the
// real backend does (the real one is Rust: pikko_apps_core::calc, tested in
// Rust and in the rig). It is deliberately small: a sum parser, the grouping,
// the unit tables and a 30-row history, enough to drive the page.
import type { AppCall } from "../gen/apps/AppCall";
import type { AppEnvelope } from "../gen/apps/AppEnvelope";
import type { CalcState } from "../gen/apps/CalcState";
import type { ConvCategory } from "../gen/apps/ConvCategory";
import type { HistoryRow } from "../gen/apps/HistoryRow";
import type { NotesSummary } from "../gen/apps/NotesSummary";
import type { Recovered } from "../gen/apps/Recovered";
import type { UnitGroup } from "../gen/apps/UnitGroup";

export interface MockNote {
  id: string;
  body: string;
  pinned: boolean;
  /** Unix seconds. */
  updated: number;
  /** What a start-up recovery replaced. */
  backup?: string;
}

export interface MockApp {
  /** Notes: the files the host has (see answer(), the notes_* calls). */
  notes: MockNote[];
  bin: MockNote[];
  /** What `notes_list` says start-up recovery kept (said once). */
  recovered: Recovered[];
  /** What `notes_summarise` answers; the default is a plain answer from this device. */
  summary: NotesSummary | null;
  /** Every call's body, in the order the page made them. */
  calls: AppCall[];
  /** The tab each call named (Office), in the same order; undefined for none. */
  tabs: (number | undefined)[];
  /** What the host keeps for the page: `calc_load_state`'s state. */
  saved: CalcState | null;
  /** "western" or "indian" (LC_NUMERIC). */
  grouping: "western" | "indian";
  history: HistoryRow[];
  /** Canned answers by call name (Settings' pages): a value, or a host
   * refusal as `{ err: "words" }`. A call with none falls through to the
   * Calculator and Notes answers, else null. */
  replies: Record<string, unknown>;
  clear(): void;
}

declare global {
  interface Window {
    __mockApp?: MockApp;
  }
}

const U = (pairs: [string, string][]) => pairs.map(([id, label]) => ({ id, label }));
const UNITS: UnitGroup[] = [
  { category: "length", units: U([["mm", "Millimetres"], ["cm", "Centimetres"], ["m", "Metres"], ["km", "Kilometres"], ["in", "Inches"], ["ft", "Feet"], ["mi", "Miles"]]) },
  { category: "mass", units: U([["g", "Grams"], ["kg", "Kilograms"], ["t", "Tonnes"], ["oz", "Ounces"], ["lb", "Pounds"]]) },
  { category: "temperature", units: U([["C", "Celsius"], ["F", "Fahrenheit"], ["K", "Kelvin"]]) },
  { category: "volume", units: U([["ml", "Millilitres"], ["l", "Litres"], ["m3", "Cubic metres"], ["tsp", "Teaspoons"], ["cup", "Cups"], ["gal", "US gallons"]]) },
  { category: "area", units: U([["cm2", "Square centimetres"], ["m2", "Square metres"], ["km2", "Square kilometres"], ["ft2", "Square feet"], ["ac", "Acres"], ["ha", "Hectares"]]) },
  { category: "speed", units: U([["m/s", "Metres per second"], ["km/h", "Kilometres per hour"], ["mph", "Miles per hour"], ["kn", "Knots"]]) },
  { category: "data", units: U([["B", "Bytes"], ["kB", "Kilobytes"], ["MB", "Megabytes"], ["GB", "Gigabytes"], ["TB", "Terabytes"], ["KiB", "Kibibytes"], ["MiB", "Mebibytes"], ["GiB", "Gibibytes"], ["TiB", "Tebibytes"]]) },
];
const FACTORS: Record<string, Record<string, number>> = {
  length: { mm: 0.001, cm: 0.01, m: 1, km: 1000, in: 0.0254, ft: 0.3048, mi: 1609.344 },
  mass: { g: 0.001, kg: 1, t: 1000, oz: 0.028349523125, lb: 0.45359237 },
  volume: { ml: 0.001, l: 1, m3: 1000, tsp: 0.00492892159375, cup: 0.2365882365, gal: 3.785411784 },
  area: { cm2: 0.0001, m2: 1, km2: 1e6, ft2: 0.09290304, ac: 4046.8564224, ha: 10000 },
  speed: { "m/s": 1, "km/h": 1 / 3.6, mph: 0.44704, kn: 1852 / 3600 },
  data: { B: 1, kB: 1e3, MB: 1e6, GB: 1e9, TB: 1e12, KiB: 1024, MiB: 1048576, GiB: 1073741824, TiB: 1099511627776 },
};

class CalcErr extends Error {}
const DIV0 = "Cannot divide by zero";
const SYNTAX = "That isn't a sum I can read";
const DOMAIN = "That has no answer";

/** The engine's grammar in a few lines (the real one is pikko_apps_core::calc). */
function evaluate(src: string, scientific: boolean, degrees: boolean): number {
  const toks = src.match(/\d+\.?\d*|\.\d+|[a-z]+|π|[+\-−×÷*/^()!%]/g);
  if (!toks || toks.join("").length !== src.replace(/\s/g, "").length) throw new CalcErr(SYNTAX);
  let i = 0;
  const peek = () => toks[i];
  const next = () => toks[i++];
  const rad = (x: number) => (degrees ? (x * Math.PI) / 180 : x);
  const deg = (x: number) => (degrees ? (x * 180) / Math.PI : x);
  const FN: Record<string, (x: number) => number> = {
    sin: (x) => Math.sin(rad(x)), cos: (x) => Math.cos(rad(x)), tan: (x) => Math.tan(rad(x)),
    asin: (x) => deg(Math.asin(x)), acos: (x) => deg(Math.acos(x)), atan: (x) => deg(Math.atan(x)),
    ln: Math.log, log: Math.log10, exp: Math.exp, sqrt: Math.sqrt,
  };
  function expr(): number {
    let v = term();
    for (;;) {
      const t = peek();
      if (t === "+") { next(); v += term(); }
      else if (t === "-" || t === "−") { next(); v -= term(); }
      else return v;
    }
  }
  function term(): number {
    let v = unary();
    for (;;) {
      const t = peek();
      if (t === "*" || t === "×") { next(); v *= unary(); }
      else if (t === "/" || t === "÷") { next(); const d = unary(); if (d === 0) throw new CalcErr(DIV0); v /= d; }
      else return v;
    }
  }
  function unary(): number {
    const t = peek();
    if (t === "-" || t === "−") { next(); return -unary(); }
    if (t === "+") { next(); return unary(); }
    return power();
  }
  function power(): number {
    const b = postfix();
    if (peek() === "^") { next(); return b ** unary(); }
    return b;
  }
  function postfix(): number {
    let v = atom();
    for (;;) {
      if (peek() === "!") { next(); if (v < 0 || v > 170 || !Number.isInteger(v)) throw new CalcErr(DOMAIN); let f = 1; for (let k = 2; k <= v; k++) f *= k; v = f; }
      else if (peek() === "%") { next(); v /= 100; }
      else return v;
    }
  }
  function atom(): number {
    const t = next();
    if (t === undefined) throw new CalcErr(SYNTAX);
    if (/^[\d.]/.test(t)) return Number.parseFloat(t);
    if (t === "(") { const v = expr(); if (next() !== ")") throw new CalcErr(SYNTAX); return v; }
    if (t === "π") return Math.PI;
    if (t === "e") return Math.E;
    const f = FN[t];
    if (f && scientific && next() === "(") { const v = expr(); if (next() !== ")") throw new CalcErr(SYNTAX); const r = f(v); if (!Number.isFinite(r)) throw new CalcErr(DOMAIN); return r; }
    throw new CalcErr(SYNTAX);
  }
  const v = expr();
  if (i !== toks.length) throw new CalcErr(SYNTAX);
  if (!Number.isFinite(v)) throw new CalcErr(DOMAIN);
  return v;
}

function group(int: string, g: "western" | "indian"): string {
  let out = "";
  for (let k = 0; k < int.length; k++) {
    const rem = int.length - k;
    if (k > 0 && (g === "western" ? rem % 3 === 0 : rem === 3 || (rem > 3 && (rem - 3) % 2 === 0))) out += ",";
    out += int[k];
  }
  return out;
}

function format(v: number, g: "western" | "indian"): string {
  if (v === 0) return "0";
  const s = String(Number.parseFloat(Math.abs(v).toPrecision(12)));
  if (s.includes("e")) return (v < 0 ? "-" : "") + s;
  const [int, frac] = s.split(".");
  return (v < 0 ? "-" : "") + group(int!, g) + (frac ? `.${frac}` : "");
}

function convert(category: ConvCategory, from: string, to: string, value: string): number | null {
  const t = value.replace(/[,\s]/g, "");
  if (t === "") return null;
  if (!/^-?(\d+\.?\d*|\.\d+)$/.test(t)) throw new CalcErr(SYNTAX);
  const v = Number.parseFloat(t);
  if (category === "temperature") {
    const k = from === "C" ? v + 273.15 : from === "F" ? ((v - 32) * 5) / 9 + 273.15 : v;
    const r = to === "C" ? k - 273.15 : to === "F" ? ((k - 273.15) * 9) / 5 + 32 : k;
    return Math.round(r * 1e9) / 1e9;
  }
  const f = FACTORS[category]!;
  if (f[from] === undefined || f[to] === undefined) throw new CalcErr(SYNTAX);
  return (v * f[from]!) / f[to]!;
}

const mock: MockApp = {
  notes: [],
  bin: [],
  recovered: [],
  summary: null,
  calls: [],
  tabs: [],
  saved: null,
  grouping: "indian",
  history: [],
  replies: {},
  clear() {
    mock.calls.length = 0;
    mock.tabs.length = 0;
  },
};

class HostErr extends Error {}

const ITEM = /^(\s*)- \[( |x|X)\] /;

function titleOf(body: string): string {
  const line = body.split("\n").map((l) => l.trim()).find((l) => l !== "");
  return [...(line ?? "")].slice(0, 80).join("");
}

function noteView(n: MockNote) {
  return { id: n.id, body: n.body, pinned: n.pinned, updated: n.updated, backup: n.backup ?? null };
}

function noteOf(id: string): MockNote {
  const n = mock.notes.find((x) => x.id === id);
  if (!n) throw new HostErr("That note isn't there any more.");
  return n;
}

function answer(body: AppCall): unknown {
  if (Object.prototype.hasOwnProperty.call(mock.replies, body.call)) {
    const r = mock.replies[body.call] as { err?: unknown } | null;
    if (r && typeof r === "object" && typeof r.err === "string" && Object.keys(r).length === 1) {
      throw new HostErr(r.err);
    }
    return r;
  }
  switch (body.call) {
    case "app_ready":
      return { state: null };
    case "calc_grouping":
      return { grouping: mock.grouping };
    case "calc_load_state":
      return { state: mock.saved, units: UNITS };
    case "calc_save_state":
      mock.saved = body.args.state;
      mock.history = body.args.state.history.slice(0, 30);
      return null;
    case "calc_eval": {
      try {
        const v = evaluate(body.args.expr, body.args.mode === "scientific", body.args.angle === "degrees");
        const text = format(v, mock.grouping);
        mock.history = [{ expr: body.args.expr, result: text }, ...mock.history].slice(0, 30);
        return { text, error: null, history: mock.history };
      } catch (e) {
        return { text: "", error: e instanceof CalcErr ? e.message : SYNTAX, history: mock.history };
      }
    }
    case "calc_convert": {
      try {
        const r = convert(body.args.category, body.args.from, body.args.to, body.args.value);
        return { text: r === null ? "" : format(r, mock.grouping), error: null, history: mock.history };
      } catch (e) {
        return { text: "", error: e instanceof CalcErr ? e.message : SYNTAX, history: mock.history };
      }
    }
    case "notes_list": {
      const notes = [...mock.notes]
        .sort((a, b) => Number(b.pinned) - Number(a.pinned) || b.updated - a.updated)
        .map((n) => ({ id: n.id, title: titleOf(n.body), updated: n.updated, pinned: n.pinned }));
      const recovered = mock.recovered;
      mock.recovered = [];
      return { notes, recovered };
    }
    case "notes_get":
      return noteView(noteOf(body.args.id));
    case "notes_new": {
      const n: MockNote = { id: crypto.randomUUID(), body: "", pinned: false, updated: Math.floor(Date.now() / 1000) };
      mock.notes.push(n);
      return noteView(n);
    }
    case "notes_draft":
      noteOf(body.args.id);
      return null;
    case "notes_save": {
      const n = noteOf(body.args.id);
      n.body = body.args.body;
      n.pinned = body.args.pinned;
      n.updated = Math.floor(Date.now() / 1000);
      return noteView(n);
    }
    case "notes_delete": {
      const n = noteOf(body.args.id);
      mock.notes = mock.notes.filter((x) => x !== n);
      mock.bin.push(n);
      return null;
    }
    case "notes_restore": {
      const n = mock.bin.find((x) => x.id === body.args.id);
      if (!n) throw new HostErr("That note isn't there any more.");
      mock.bin = mock.bin.filter((x) => x !== n);
      mock.notes.push(n);
      return null;
    }
    case "notes_toggle_item": {
      const n = noteOf(body.args.id);
      n.body = n.body
        .split("\n")
        .map((l, i) => {
          const m = ITEM.exec(l);
          return i === body.args.line && m ? `${m[1]}- [${m[2] === " " ? "x" : " "}] ${l.slice(m[0].length)}` : l;
        })
        .join("\n");
      return noteView(n);
    }
    case "notes_summarise":
      noteOf(body.args.id);
      return mock.summary ?? { kind: "done", message: "Milk, eggs and bread.", place: "device" };
    case "notes_cloud_choice":
      return null;
    default:
      return null;
  }
}

window.__mockApp = mock;
window.webkit = {
  messageHandlers: {
    pikko: {
      postMessage(message: string): Promise<unknown> {
        const env = JSON.parse(message) as AppEnvelope;
        mock.calls.push(env.body);
        mock.tabs.push(env.tab);
        try {
          return Promise.resolve({ id: env.id, ok: answer(env.body), err: null });
        } catch (e) {
          if (e instanceof HostErr) return Promise.resolve({ id: env.id, ok: null, err: e.message });
          throw e;
        }
      },
    },
  },
};
