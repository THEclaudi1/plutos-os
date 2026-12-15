// The shell's see-only PAP trees (Task 15): the dock, the menu bar, the app
// grid and the home publish what they show (startShellProvider in
// src/lib/bridge.ts) as frames with no action and no verb; every other shell
// surface (the cc bar, banners, dialogs, the lock screen, the greeter...)
// never starts a provider; a protected element (an approval card, a banner)
// is never read; and a shell page never runs or answers an invoke.
import { expect, test, type Page } from "@playwright/test";
import type { Call } from "../src/gen/Call";
import type { Event } from "../src/gen/Event";
import type { PapPageFrame, PapPageNode } from "../src/lib/pap/types";
import { calls, emit, mount } from "./harness";

const ID = "6f1c2b9e-3d4a-4f5b-8c7d-9e0f1a2b3c4d";

const DOCK: Event = {
  event: "dock",
  data: {
    pinned: [
      { desktop_id: "org.gnome.Nautilus.desktop", name: "Files", detail: null, windows: [], active_window: null },
      { desktop_id: "org.gnome.Ptyxis.desktop", name: "Terminal", detail: null, windows: [], active_window: null },
    ],
    running: [],
  },
};

const APPROVAL: Event = {
  event: "agent_card",
  data: {
    kind: "needs_approval",
    id: ID,
    summary: "I'll free up 22 GB. This is exactly what goes.",
    details: ["Browser cache, 6.1 GB"],
    not_run: [],
    approve_label: "Free up 22 GB",
    place: "device",
  },
};

/** The host says the page is observed as soon as it opens its tree. */
const OBSERVED = { replies: { pap_open: { ok: { on: true } } } };

type FrameCall = Extract<Call, { call: "pap_frame" }>;

async function frames(page: Page): Promise<PapPageFrame[]> {
  return (await calls(page)).filter((c): c is FrameCall => c.call === "pap_frame").map((c) => c.args.frame as PapPageFrame);
}

/** Every node the frames so far carry (snapshot nodes and diff upserts). */
async function nodes(page: Page): Promise<PapPageNode[]> {
  return (await frames(page)).flatMap((f) => (f.kind === "snapshot" ? f.nodes : f.kind === "diff" ? f.upserts : []));
}

/** Waits for a whole snapshot (its last part). */
async function snapshotSent(page: Page) {
  await expect.poll(async () => (await frames(page)).some((f) => f.kind === "snapshot" && !f.more)).toBe(true);
}

/** Waits until a frame has carried a node named `name` (the page's events
 * render after its first snapshot, so a later diff may bring it). */
async function named(page: Page, name: string): Promise<PapPageNode> {
  await expect.poll(async () => (await nodes(page)).some((n) => n.name === name)).toBe(true);
  return (await nodes(page)).find((n) => n.name === name)!;
}

/** Every text a node carries, for looking for what must never be read. */
const texts = (n: PapPageNode) => [n.name, n.description, n.key, n.value?.text].filter((t): t is string => typeof t === "string");

const PUBLISHING: [surface: string, events: Event[], shows: string][] = [
  ["dock", [DOCK], "Files"],
  ["menubar", [], ""],
  ["appsgrid", [], ""],
  ["home", [], ""],
];

for (const [surface, events, shows] of PUBLISHING) {
  test(`${surface}_publishes_a_see_only_tree`, async ({ page }) => {
    await mount(page, surface, events, OBSERVED);
    await snapshotSent(page);
    if (shows) await named(page, shows);
    const all = await frames(page);
    for (const f of all) {
      if (f.kind === "snapshot" || f.kind === "diff") {
        expect(f.actions, `${surface}: verbs in a ${f.kind}`).toBeUndefined();
      }
      if (f.kind === "snapshot") expect(f.documents).toBeUndefined();
    }
    const list = await nodes(page);
    expect(list.length).toBeGreaterThan(0);
    for (const n of list) expect(n.actions, `${surface}: node ${n.id} (${n.role} ${n.name})`).toBeUndefined();
  });
}

test("dock_items_are_listed_without_actions", async ({ page }) => {
  await mount(page, "dock", [DOCK], OBSERVED);
  await snapshotSent(page);
  const files = await named(page, "Files");
  expect(files.role).toBe("Button");
  expect(files.actions).toBeUndefined();
});

test("a_card_on_the_dock_is_never_read", async ({ page }) => {
  await mount(page, "dock", [DOCK], OBSERVED);
  await snapshotSent(page);
  await named(page, "Files");
  await emit(page, APPROVAL);
  await expect(page.getByText("Free up 22 GB", { exact: true })).toBeVisible();
  // Whatever diffs the card brought, and then a whole fresh read: none says it.
  await page.waitForTimeout(400);
  const snapshots = async () => (await frames(page)).filter((f) => f.kind === "snapshot" && !f.more).length;
  const before = await snapshots();
  await emit(page, { event: "pap_resync" });
  await expect.poll(snapshots).toBeGreaterThan(before);
  expect((await nodes(page)).some((n) => n.name === "Files")).toBe(true);
  for (const n of await nodes(page)) {
    for (const t of texts(n)) {
      expect(t, `node ${n.id}`).not.toMatch(/22 GB|Browser cache|exactly what goes/);
    }
  }
});

const NEVER: [surface: string, query?: string][] = [
  ["ccbar"],
  ["banners"],
  ["history"],
  ["dialog"],
  ["dialog", "?kind=power"],
  ["lock"],
  ["greeter"],
  ["firstrun"],
  ["control"],
  ["cmdbar"],
  ["osd"],
  ["overview"],
  ["shotbar"],
  ["wallpaper"],
];

for (const [surface, query] of NEVER) {
  test(`${surface}${query ? "_power" : ""}_never_starts_a_provider`, async ({ page }) => {
    await mount(page, surface, [], { ...OBSERVED, query });
    // Even told it is observed, it sends nothing.
    await emit(page, { event: "pap_observed", data: { on: true } }, { event: "pap_resync" });
    await page.waitForTimeout(500);
    const pap = (await calls(page)).filter((c) => c.call.startsWith("pap_"));
    expect(pap, surface).toEqual([]);
  });
}

test("a_shell_page_never_runs_or_answers_an_invoke", async ({ page }) => {
  await mount(page, "dock", [DOCK], OBSERVED);
  await snapshotSent(page);
  const files = await named(page, "Files");
  // As the host would send it; a shell host never does.
  await page.evaluate((node) => {
    const invoke = { requestId: 7, node, action: 1, params: {}, deadlineUnixMs: String(Date.now() + 2000) };
    window.__pikko?.onEvent(JSON.stringify({ event: "pap_invoke", data: invoke }));
  }, files.id);
  await page.waitForTimeout(500);
  const made = (await calls(page)).map((c) => c.call);
  expect(made).not.toContain("apps_launch");
  expect(made.filter((c) => c.startsWith("pap_") && c !== "pap_frame" && c !== "pap_open")).toEqual([]);
});

test("pap_observed_off_stops_the_frames", async ({ page }) => {
  await mount(page, "dock", [DOCK], OBSERVED);
  await snapshotSent(page);
  await named(page, "Files");
  await emit(page, { event: "pap_observed", data: { on: false } });
  await page.waitForTimeout(100);
  const before = (await frames(page)).length;
  await emit(page, APPROVAL);
  await page.waitForTimeout(500);
  expect((await frames(page)).length).toBe(before);
});

test("a_resync_sends_a_fresh_snapshot", async ({ page }) => {
  await mount(page, "dock", [DOCK], OBSERVED);
  await snapshotSent(page);
  const snapshots = async () => (await frames(page)).filter((f) => f.kind === "snapshot").length;
  const before = await snapshots();
  await emit(page, { event: "pap_resync" });
  await expect.poll(snapshots).toBeGreaterThan(before);
  const opens = (await calls(page)).filter((c) => c.call === "pap_open").length;
  expect(opens).toBe(2);
});
