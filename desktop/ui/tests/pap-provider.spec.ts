// The PAP web provider (src/lib/pap): the page <-> host JSON contract against
// docs/design/pap/pap-v1.proto, and the frames it sends for the fixture pages
// in src/surfaces/testpage/pap/fixture.ts (window.__papFrames).
import { expect, test, type Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import ts from "typescript";
import { mount } from "./harness";
import * as pap from "../src/lib/pap/types";
import type {
  PapPageFrame,
  PapPageNode,
  PapSnapshotFrame,
  PapTextDeltaFrame,
  PapDiffFrame,
} from "../src/lib/pap/types";
import { cpLength, cpToUtf16, splitText, textDelta, utf16ToCp } from "../src/lib/pap/text";

const REPO = resolve(import.meta.dirname, "../../..");
const PROTO = readFileSync(resolve(REPO, "docs/design/pap/pap-v1.proto"), "utf8");
const TYPES = readFileSync(resolve(import.meta.dirname, "../src/lib/pap/types.ts"), "utf8");
const SCHEMA_LIB = readFileSync(resolve(REPO, "core/pap-schema/src/lib.rs"), "utf8");

// ---------------------------------------------------------------------------
// Reading the proto and types.ts
// ---------------------------------------------------------------------------

/** Every message's field names (oneof members included, reserved left out). */
function protoMessages(): Map<string, string[]> {
  const out = new Map<string, string[]>();
  const body = PROTO.replace(/\/\/[^\n]*/g, "");
  for (const m of body.matchAll(/\bmessage\s+(\w+)\s*\{/g)) {
    // The message's own block, braces balanced (oneof blocks sit inside).
    let depth = 0;
    let i = m.index! + m[0].length - 1;
    const start = i;
    for (; i < body.length; i++) {
      if (body[i] === "{") depth++;
      if (body[i] === "}" && --depth === 0) break;
    }
    const block = body.slice(start + 1, i);
    const fields = [...block.matchAll(/^\s*(?:optional\s+|repeated\s+)?[\w.]+\s+(\w+)\s*=\s*\d+\s*;/gm)].map((f) => f[1]!);
    out.set(m[1]!, fields);
  }
  return out;
}

/** An enum's value names, in order, with their numbers. */
function protoEnum(name: string): [string, number][] {
  const block = new RegExp(`enum\\s+${name}\\s*\\{([^}]*)\\}`).exec(PROTO)![1]!.replace(/\/\/[^\n]*/g, "");
  return [...block.matchAll(/(\w+)\s*=\s*(\d+)\s*;/g)].map((v) => [v[1]!, Number(v[2])]);
}

/** The property names an interface in types.ts declares (its own and those
 * of the interfaces it extends there). */
function tsFields(name: string): string[] {
  const file = ts.createSourceFile("types.ts", TYPES, ts.ScriptTarget.Latest, true);
  const decls = new Map<string, ts.InterfaceDeclaration>();
  file.forEachChild((n) => {
    if (ts.isInterfaceDeclaration(n)) decls.set(n.name.text, n);
  });
  const walk = (n: string): string[] => {
    const d = decls.get(n);
    if (!d) throw new Error(`types.ts has no interface ${n}`);
    const own = d.members.flatMap((m) => (m.name && ts.isIdentifier(m.name) ? [m.name.text] : []));
    const inherited = (d.heritageClauses ?? []).flatMap((h) => h.types.flatMap((t) => walk(t.expression.getText(file))));
    return [...inherited, ...own];
  };
  return walk(name);
}

const camel = (s: string) => s.replace(/_([a-z])/g, (_, c: string) => c.toUpperCase());
const upperCamel = (s: string) => s.toLowerCase().replace(/(^|_)([a-z0-9])/g, (_, _u: string, c: string) => c.toUpperCase());

/** Proto message -> the types.ts interface that is its JSON twin. */
const TWINS: Record<string, string> = {
  Node: "PapPageNode",
  Value: "PapValueJson",
  Rect: "PapRect",
  Relation: "PapRelationJson",
  TextInfo: "PapTextInfoJson",
  Snapshot: "PapSnapshotFrame",
  Diff: "PapDiffFrame",
  TextDelta: "PapTextDeltaFrame",
  Settle: "PapSettleFrame",
  Activated: "PapActivatedFrame",
  ActionDescriptor: "ActionDescriptorJson",
  ParamSpec: "ParamSpecJson",
  Invoke: "PapPageInvoke",
  InvokeResult: "PapPageResult",
};
/** Proto fields with no JSON twin: the page sends strings inline, so the
 * string table (new_strings) is the host's alone. */
const HOST_ONLY = new Set(["new_strings"]);
/** Fields a page frame (Pap*Frame) has beside its body: header fields. */
const FRAME_HEADER = new Set(["seq", "kind"]);

// ---------------------------------------------------------------------------
// Frames
// ---------------------------------------------------------------------------

async function open(page: Page, fixture: string, observe = true) {
  await mount(page, "testpage", [], { query: `?probe=pap&fixture=${fixture}${observe ? "" : "&observe=0"}` });
}

function frames(page: Page): Promise<PapPageFrame[]> {
  return page.evaluate(() => structuredClone(window.__papFrames!));
}

/** Two animation frames and a moment: any batched diff has been sent. */
function settled(page: Page) {
  return page.evaluate(
    () => new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(r, 50)))),
  );
}

/** The frames of the first complete snapshot part sequence, from `from`. */
async function firstSnapshot(page: Page, from = 0): Promise<PapPageFrame[]> {
  await expect
    .poll(async () => (await frames(page)).slice(from).some((f) => f.kind === "snapshot" && !f.more))
    .toBe(true);
  const all = (await frames(page)).slice(from);
  const end = all.findIndex((f) => f.kind === "snapshot" && !f.more);
  return all.slice(0, end + 1);
}

function nodesOf(seq: PapPageFrame[]): PapPageNode[] {
  return seq.flatMap((f) => (f.kind === "snapshot" ? f.nodes : []));
}

function jsonBytes(f: unknown): number {
  return Buffer.byteLength(JSON.stringify(f), "utf8");
}

/** Applies text deltas to `value` in code points, as the host's mirror does. */
function applyDeltas(value: string, deltas: PapTextDeltaFrame[]): string {
  let cps = [...value];
  for (const d of deltas) {
    expect(d.start + d.deleteLen).toBeLessThanOrEqual(cps.length);
    cps = [...cps.slice(0, d.start), ...d.insert, ...cps.slice(d.start + d.deleteLen)];
  }
  return cps.join("");
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

test("contract names match pap-v1.proto", () => {
  const messages = protoMessages();
  for (const [message, twin] of Object.entries(TWINS)) {
    const fields = messages.get(message);
    expect(fields, `proto message ${message}`).toBeDefined();
    // *_ref fields are sent inline under the name without _ref; reserved 6
    // (Invoke.wait_for) is not a field, so it is never read.
    const want = fields!.filter((f) => !HOST_ONLY.has(f)).map((f) => camel(f.replace(/_ref$/, "")));
    const got = tsFields(twin).filter((f) => !(twin.endsWith("Frame") && FRAME_HEADER.has(f)));
    expect([...got].sort(), `${twin} mirrors ${message}`).toEqual([...want].sort());
  }
  expect(tsFields("PapPageInvoke")).not.toContain("waitFor");

  // Roles: AccessKit's variant names with the proto's numbers, ROLE_DESKTOP
  // = 1000 included.
  const roles = protoEnum("Role").map(([n, v]) => [upperCamel(n.replace(/^ROLE_/, "")), v]);
  expect(Object.entries(pap.ROLES)).toEqual(roles);
  expect(pap.ROLES.Desktop).toBe(1000);
  expect(pap.ROLES.TextInput).toBe(17);

  // The string enums are the proto's names without prefix, in lower case.
  const names = (e: string, prefix: string) =>
    protoEnum(e)
      .filter(([n]) => !n.endsWith("_UNSPECIFIED"))
      .map(([n]) => n.slice(prefix.length).toLowerCase());
  expect([...pap.PARAM_KINDS]).toEqual(names("ParamKind", "PARAM_KIND_"));
  expect([...pap.RISKS]).toEqual(names("Risk", "RISK_"));
  expect([...pap.UNDO_KINDS]).toEqual(names("UndoKind", "UNDO_KIND_"));
  expect([...pap.INVOKE_STATUSES]).toEqual(names("InvokeStatus", "INVOKE_STATUS_"));
  expect([...pap.RELATION_KINDS]).toEqual(names("RelationKind", "RELATION_KIND_"));

  // State bits and part limits as pap-schema has them.
  const rustConst = (name: string) => {
    const m = new RegExp(`pub const ${name}: \\w+ = ([^;]+);`).exec(SCHEMA_LIB);
    expect(m, name).not.toBeNull();
    const [a, op, b] = m![1]!.replaceAll("_", "").split(/\s*(<<|\*)\s*/);
    return op === "<<" ? Number(a) << Number(b) : op === "*" ? Number(a) * Number(b) : Number(a);
  };
  for (const [bit, value] of Object.entries(pap.STATE)) expect(value, bit).toBe(rustConst(bit));
  expect(Object.keys(pap.STATE)).toHaveLength(11);
  expect(pap.MAX_PART_BYTES).toBe(rustConst("MAX_PART_BYTES"));
  expect(pap.MAX_PART_NODES).toBe(rustConst("MAX_PART_NODES"));
  expect(pap.LONG_VALUE_BYTES).toBe(rustConst("LONG_VALUE_BYTES"));
  expect(pap.STANDARD_VERBS).toEqual({
    press: 1,
    focus: 2,
    set_value: 3,
    select: 4,
    expand: 5,
    collapse: 6,
    scroll_into_view: 7,
    scroll_by: 8,
    context_menu: 9,
  });
  expect(pap.FIRST_APP_VERB).toBe(100);
});

test("deadline is a u64 decimal string compared without precision loss", () => {
  expect(pap.isLate("1765000000123", 1765000000123)).toBe(false);
  expect(pap.isLate("1765000000123", 1765000000124)).toBe(true);
  // Past 2^53 a JS number can't hold it; the string still compares exactly.
  expect(pap.isLate("18446744073709551615", Date.now())).toBe(false);
  expect(pap.isLate("9007199254740993", 9007199254740992)).toBe(false);
  // Anything that is not a u64 in decimal is late: the invoke never runs.
  for (const bad of ["", "-1", "1e3", "0x10", " 5", "18446744073709551616", "1.5"]) {
    expect(pap.isLate(bad, 0), bad).toBe(true);
  }
});

test("text offsets count code points, not UTF-16 units", () => {
  const tamil = "தமிழ்"; // 5 code points, 5 UTF-16 units, 15 UTF-8 bytes
  const s = `${tamil} 😀x`; // 8 code points, 9 UTF-16 units
  expect(cpLength(tamil)).toBe(5);
  expect(cpLength(s)).toBe(8);
  expect(utf16ToCp(s, s.length)).toBe(8);
  expect(utf16ToCp(s, 6)).toBe(6); // before the emoji
  expect(utf16ToCp(s, 8)).toBe(7); // after it
  expect(utf16ToCp(s, 7)).toBe(6); // inside it: clamped to its start
  expect(cpToUtf16(s, 7)).toBe(8);
  expect(textDelta(s, `${s}!`)).toEqual({ start: 8, deleteLen: 0, insert: "!" });
  expect(textDelta(`${tamil} 😀`, `${tamil} 😀 வணக்கம்`)).toEqual({ start: 7, deleteLen: 0, insert: " வணக்கம்" });
  // Two emoji share their high surrogate: the edit never splits a pair.
  expect(textDelta("a😀b", "a😁b")).toEqual({ start: 1, deleteLen: 1, insert: "😁" });
  expect(textDelta("😀😀", "😀")).toEqual({ start: 1, deleteLen: 1, insert: "" });
  expect(textDelta("தமிழ்", "தமிழ")).toEqual({ start: 4, deleteLen: 1, insert: "" });
  expect(textDelta("same", "same")).toBeNull();
  // Cut for frames: every piece fits as JSON, pieces join back, and no
  // piece ends inside a surrogate pair.
  const long = `"${"😀தமிழ்\\\n".repeat(3000)}`;
  const pieces = splitText(long, 4096);
  expect(pieces.join("")).toBe(long);
  for (const p of pieces) {
    expect(Buffer.byteLength(JSON.stringify(p))).toBeLessThanOrEqual(4096);
    expect(/[\uD800-\uDBFF]$/.test(p)).toBe(false);
  }
});

test("first frame is a snapshot with keys and roles", async ({ page }) => {
  await open(page, "basic");
  const seq = await firstSnapshot(page);
  expect(seq[0]).toMatchObject({ seq: 1, kind: "snapshot" });
  seq.forEach((f, i) => expect(f.seq).toBe(i + 1));
  const nodes = nodesOf(seq);
  const save = nodes.find((n) => n.key === "save");
  expect(save).toMatchObject({ key: "save", role: "Button", name: "Save" });
  expect(save!.states! & pap.STATE.ENABLED).toBeTruthy();
  expect(save!.actions).toContain(pap.STANDARD_VERBS.press);
  expect(nodes.find((n) => n.key === "notes")).toMatchObject({ role: "MultilineTextInput", name: "Notes" });
  expect(nodes.find((n) => n.name === "Practice")).toMatchObject({ role: "Heading" });
  expect(nodes.find((n) => n.name === "Help")).toMatchObject({ role: "Link" });
  // The root is the provider's root and lists its children in order.
  const snap = seq[0] as PapSnapshotFrame;
  const root = nodes.find((n) => n.id === snap.root)!;
  expect(root.name).toBe("PAP fixture");
  expect(root.children).toContain(save!.id);
  // Bounds are the element's rectangle in surface pixels.
  const rect = await page.locator("[data-pap-key=save]").evaluate((b) => {
    const r = b.getBoundingClientRect();
    return { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height) };
  });
  expect(save!.bounds).toEqual(rect);
  // No helper-only bit, ever.
  for (const n of nodes) expect((n.states ?? 0) & pap.STATE.HIDDEN).toBe(0);
});

test("changing one attribute sends one field", async ({ page }) => {
  await open(page, "basic");
  const seq = await firstSnapshot(page);
  const save = nodesOf(seq).find((n) => n.key === "save")!;
  await settled(page);
  const before = (await frames(page)).length;
  await page.locator("[data-pap-key=save]").evaluate((b) => ((b as HTMLButtonElement).disabled = true));
  await expect.poll(async () => (await frames(page)).length).toBeGreaterThan(before);
  await settled(page);
  const after = (await frames(page)).slice(before);
  expect(after).toHaveLength(1);
  const diff = after[0] as PapDiffFrame;
  expect(diff.kind).toBe("diff");
  expect(diff.seq).toBe(before + 1);
  expect(diff.removed).toEqual([]);
  expect(diff.upserts).toEqual([{ id: save.id, states: save.states! & ~pap.STATE.ENABLED }]);
});

test("password input never carries a value", async ({ page }) => {
  await open(page, "basic");
  const seq = await firstSnapshot(page);
  const pw = nodesOf(seq).find((n) => n.key === "password")!;
  expect(pw.role).toBe("PasswordInput");
  expect(pw.states! & pap.STATE.SECURE).toBeTruthy();
  expect(pw).not.toHaveProperty("value");
  expect(pw.actions ?? []).not.toContain(pap.STANDARD_VERBS.set_value);

  await page.locator("[data-pap-key=password]").click();
  await page.keyboard.type("xyzzy");
  await settled(page);
  // Shown as text ("show password") it is still secure for its lifetime.
  await page.locator("[data-pap-key=password]").evaluate((i) => ((i as HTMLInputElement).type = "text"));
  await page.keyboard.type("plugh");
  await settled(page);
  await page.evaluate(() => window.__papProvider!.snapshot());
  await settled(page);

  const all = await frames(page);
  const text = JSON.stringify(all);
  for (const secret of ["hunter2", "xyzzy", "plugh"]) expect(text).not.toContain(secret);
  expect(all.filter((f) => f.kind === "text_delta" && f.node === pw.id)).toEqual([]);
  for (const f of all) {
    const ns = f.kind === "snapshot" ? f.nodes : f.kind === "diff" ? f.upserts : [];
    for (const n of ns.filter((n) => n.id === pw.id)) {
      expect(n).not.toHaveProperty("value");
      expect(n).not.toHaveProperty("text");
      if (n.states !== undefined) expect(n.states & pap.STATE.SECURE).toBeTruthy();
    }
  }
});

test("typing in a long textarea sends text deltas", async ({ page }) => {
  await open(page, "typing");
  const seq = await firstSnapshot(page);
  const essay = nodesOf(seq).find((n) => n.key === "essay")!;
  const original = await page.evaluate(() => window.__papExpected!);
  expect(Buffer.byteLength(original)).toBeGreaterThanOrEqual(10_000);
  expect(essay.value).toEqual({ text: original });

  await page.locator("[data-pap-key=essay]").evaluate((t) => {
    const a = t as HTMLTextAreaElement;
    a.focus();
    a.setSelectionRange(a.value.length, a.value.length);
  });
  await settled(page);
  const before = (await frames(page)).length;
  await page.keyboard.type("abc");
  await settled(page);
  const after = (await frames(page)).slice(before);
  expect(after.filter((f) => f.kind === "snapshot")).toEqual([]);
  const deltas = after.filter((f): f is PapTextDeltaFrame => f.kind === "text_delta");
  expect(deltas.length).toBeGreaterThanOrEqual(1);
  expect(deltas.length).toBeLessThanOrEqual(3);
  for (const d of deltas) expect(d.node).toBe(essay.id);
  // The first insert lands after the Tamil and emoji text, in code points.
  expect(deltas[0]!.start).toBe([...original].length);
  expect(applyDeltas(original, deltas)).toBe(`${original}abc`);
  // No diff resends the value; the caret is in code points too.
  const ups = after.flatMap((f) => (f.kind === "diff" ? f.upserts : [])).filter((n) => n.id === essay.id);
  for (const u of ups) expect(u).not.toHaveProperty("value");
  const caret = ups.flatMap((u) => (u.text?.caret !== undefined ? [u.text.caret] : [])).at(-1);
  expect(caret).toBe([...original].length + 3);
});

test("caret and selection count code points", async ({ page }) => {
  await open(page, "basic");
  const seq = await firstSnapshot(page);
  const notes = nodesOf(seq).find((n) => n.key === "notes")!;
  await page.locator("[data-pap-key=notes]").evaluate((t) => {
    const a = t as HTMLTextAreaElement;
    a.focus();
    a.value = "தமிழ் 😀 ok"; // 10 code points, 11 UTF-16 units
    a.dispatchEvent(new Event("input", { bubbles: true }));
    a.setSelectionRange(6, 8); // the emoji
  });
  await settled(page);
  await page.evaluate(() => window.__papProvider!.snapshot());
  const all = await frames(page);
  const last = all.findLastIndex((f) => f.kind === "snapshot" && f.seq > seq.length);
  const fresh = nodesOf(all.slice(0, last + 1).slice(seq.length)).filter((n) => n.id === notes.id).at(-1)!;
  expect(fresh.value).toEqual({ text: "தமிழ் 😀 ok" });
  expect(fresh.text).toEqual({ caret: 7, selectionStart: 6, selectionEnd: 7 });
  expect(fresh.states! & pap.STATE.FOCUSED).toBeTruthy();
  const focus = (all[last] as PapSnapshotFrame).focus;
  expect(focus).toBe(notes.id);
});

test("long_doc_is_sent_in_parts", async ({ page }) => {
  await open(page, "longdoc");
  const seq = await firstSnapshot(page);
  const text = await page.evaluate(() => window.__papExpected!);
  expect(Buffer.byteLength(text)).toBeGreaterThanOrEqual(300_000);
  for (const f of seq) expect(jsonBytes(f), `frame ${f.seq}`).toBeLessThanOrEqual(pap.MAX_PART_BYTES);
  const doc = nodesOf(seq).find((n) => n.key === "doc")!;
  expect(doc.role).toBe("MultilineTextInput");
  expect(doc.value).toEqual({ text: "" });
  // The deltas sit inside the sequence: after the part with the node,
  // before the last part.
  const nodePart = seq.findIndex((f) => f.kind === "snapshot" && f.nodes.some((n) => n.id === doc.id));
  const deltaAt = seq.flatMap((f, i) => (f.kind === "text_delta" ? [i] : []));
  expect(deltaAt.length).toBeGreaterThanOrEqual(5);
  expect(Math.min(...deltaAt)).toBeGreaterThan(nodePart);
  expect(seq.at(-1)).toMatchObject({ kind: "snapshot", more: false });
  for (const f of seq.slice(0, -1)) if (f.kind === "snapshot") expect(f.more).toBe(true);
  const deltas = seq.filter((f): f is PapTextDeltaFrame => f.kind === "text_delta");
  let got = "";
  for (const d of deltas) {
    expect(d).toMatchObject({ node: doc.id, deleteLen: 0, start: [...got].length });
    got += d.insert;
  }
  expect(got).toBe(text);
});

test("parts never exceed 2,000 nodes", async ({ page }) => {
  await open(page, "many");
  const seq = await firstSnapshot(page);
  const parts = seq.filter((f): f is PapSnapshotFrame => f.kind === "snapshot");
  expect(parts.length).toBeGreaterThanOrEqual(3);
  for (const p of parts) {
    expect(p.nodes.length).toBeLessThanOrEqual(pap.MAX_PART_NODES);
    expect(jsonBytes(p)).toBeLessThanOrEqual(pap.MAX_PART_BYTES);
    expect(p.root).toBe(parts[0]!.root);
  }
  const buttons = nodesOf(seq).filter((n) => n.role === "Button");
  expect(buttons).toHaveLength(5000);
  // Scrolled out of the surface: offscreen.
  const last = buttons.find((n) => n.name === "Item 5000")!;
  expect(last.states! & pap.STATE.OFFSCREEN).toBeTruthy();
  expect(buttons.find((n) => n.name === "Item 1")!.states! & pap.STATE.OFFSCREEN).toBe(0);
});

test("5,000-row grid sends visible rows and a count", async ({ page }) => {
  await open(page, "grid");
  const seq = await firstSnapshot(page);
  const nodes = nodesOf(seq);
  const grid = nodes.find((n) => n.key === "marks")!;
  expect(grid).toMatchObject({ role: "Grid", name: "Marks", rowCount: 5000 });
  const visible = () =>
    page.locator("[data-pap-key=marks]").evaluate((g) => {
      const box = g.getBoundingClientRect();
      return [...g.querySelectorAll("[role=row]")]
        .filter((r) => {
          const b = r.getBoundingClientRect();
          return b.bottom > box.top && b.top < box.bottom;
        })
        .map((r) => [...r.children].map((c) => c.textContent).join(" "));
    });
  const want = await visible();
  expect(want.length).toBeGreaterThan(0);
  expect(want.length).toBeLessThan(40);
  const rows = nodes.filter((n) => n.role === "Row");
  expect(rows.map((r) => r.name)).toEqual(want);
  expect(grid.children).toEqual(rows.map((r) => r.id));

  // Scrolled half way: the rows there arrive, the ones above leave.
  const before = (await frames(page)).length;
  await page.locator("[data-pap-key=marks]").evaluate((g) => (g.scrollTop = 2500 * 24));
  await expect
    .poll(async () => {
      const ups = (await frames(page)).slice(before).flatMap((f) => (f.kind === "diff" ? f.upserts : []));
      return ups.some((n) => n.role === "Row" && n.name?.startsWith("Row 2501 "));
    })
    .toBe(true);
  const diffs = (await frames(page)).slice(before).filter((f): f is PapDiffFrame => f.kind === "diff");
  expect(diffs.flatMap((d) => d.removed)).toEqual(expect.arrayContaining(rows.map((r) => r.id)));
  for (const d of diffs) expect(d.upserts.length).toBeLessThanOrEqual(pap.MAX_PART_NODES);
});

test("nothing is built while not observed", async ({ page }) => {
  await open(page, "basic", false);
  // Count every DOM read the provider would make inside the fixture.
  await page.evaluate(() => {
    const w = window as unknown as { __papReads: number };
    w.__papReads = 0;
    const root = document.querySelector("section[aria-label='PAP fixture']")!;
    for (const name of ["getBoundingClientRect", "checkVisibility", "getAttribute", "hasAttribute"] as const) {
      const orig = Element.prototype[name] as (...a: unknown[]) => unknown;
      (Element.prototype as unknown as Record<string, unknown>)[name] = function (this: Element, ...a: unknown[]) {
        if (root.contains(this)) w.__papReads++;
        return orig.apply(this, a);
      };
    }
  });
  await page.evaluate(() => {
    const root = document.querySelector("section[aria-label='PAP fixture']")!;
    const b = document.createElement("button");
    b.textContent = "Added";
    b.setAttribute("data-pap-key", "added");
    root.append(b);
    root.querySelector("[data-pap-key=save]")!.setAttribute("aria-pressed", "true");
    b.focus();
    window.__papProvider!.settle(true);
  });
  // Focused from the page, not with a locator: the page's DOM reads are
  // the provider's alone.
  await page.evaluate(() => (document.querySelector("[data-pap-key=notes]") as HTMLElement).focus());
  await page.keyboard.type("hi");
  await settled(page);
  expect(await frames(page)).toEqual([]);
  expect(await page.evaluate(() => (window as unknown as { __papReads: number }).__papReads)).toBe(0);

  await page.evaluate(() => window.__papProvider!.observed(true));
  const seq = await firstSnapshot(page);
  expect(seq[0]!.seq).toBe(1);
  expect(nodesOf(seq).find((n) => n.key === "added")).toMatchObject({ role: "Button", name: "Added" });
  // Busy said while unobserved is told once observed, after the snapshot.
  await settled(page);
  const all = await frames(page);
  expect(all[seq.length]).toMatchObject({ kind: "settle", busy: true });

  // Off again: nothing more is sent, whatever changes.
  await page.evaluate(() => window.__papProvider!.observed(false));
  const n = (await frames(page)).length;
  await page.locator("[data-pap-key=added]").evaluate((b) => b.remove());
  await settled(page);
  expect(await frames(page)).toHaveLength(n);
});

test("removed element's id is never reused", async ({ page }) => {
  await open(page, "basic");
  const seq = await firstSnapshot(page);
  const ids = new Set(nodesOf(seq).map((n) => n.id));
  const save = nodesOf(seq).find((n) => n.key === "save")!;
  await settled(page);
  let from = (await frames(page)).length;
  // Gone, then put back: the same element comes back under a new id.
  await page.evaluate(() => {
    const b = document.querySelector("[data-pap-key=save]")!;
    (window as unknown as { __saved: Element }).__saved = b;
    b.remove();
  });
  await expect
    .poll(async () => (await frames(page)).slice(from).some((f) => f.kind === "diff" && f.removed.includes(save.id)))
    .toBe(true);
  await settled(page);
  from = (await frames(page)).length;
  await page.evaluate(() => {
    const root = document.querySelector("section[aria-label='PAP fixture']")!;
    root.append((window as unknown as { __saved: Element }).__saved);
    const n = document.createElement("button");
    n.textContent = "New";
    root.append(n);
  });
  await expect
    .poll(async () => (await frames(page)).slice(from).some((f) => f.kind === "diff" && f.upserts.some((u) => u.key === "save")))
    .toBe(true);
  const ups = (await frames(page)).slice(from).flatMap((f) => (f.kind === "diff" ? f.upserts : []));
  const back = ups.find((u) => u.key === "save")!;
  const added = ups.find((u) => u.name === "New")!;
  for (const u of [back, added]) {
    expect(ids.has(u.id)).toBe(false);
    expect(u.id).toBeGreaterThan(Math.max(...ids));
    // A node new to the consumer is sent whole.
    expect(u).toMatchObject({ role: "Button" });
    expect(u.bounds).toBeDefined();
  }
  expect(back.id).not.toBe(added.id);
});
