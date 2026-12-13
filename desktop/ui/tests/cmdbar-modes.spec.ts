import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import type { AgentCard } from "../src/gen/AgentCard";
import type { Call } from "../src/gen/Call";
import type { ClipView } from "../src/gen/ClipView";
import type { SnippetView } from "../src/gen/SnippetView";
import type { WindowView } from "../src/gen/WindowView";
import type { MockReply } from "../src/lib/mock-bridge";
import { calls, clearCalls, emit, mount } from "./harness";

// The command bar's other modes: Clipboard, Snippets, Windows and AI chat.
// Clipboard text, snippets and window titles are outside text, shown as
// text nodes only; AI chat sends agentd only what is typed in it.

const CLIPS: ClipView[] = [
  {
    id: 4,
    kind: "text",
    title: "Meeting moved to 3 pm",
    body: "Meeting moved to 3 pm",
    detail: "21 characters",
    pinned: true,
  },
  {
    id: 7,
    kind: "text",
    title: "<b>ssh</b> notes",
    body: "<b>ssh</b> notes\nsecond line <img src=\"http://10.0.2.2/x\">",
    detail: "2 lines",
    pinned: false,
  },
  { id: 6, kind: "image", title: "Image", body: "", detail: "640 × 480", pinned: false },
  {
    id: 5,
    kind: "text",
    title: "https://example.org/a/very/long/path",
    body: "https://example.org/a/very/long/path",
    detail: "36 characters",
    pinned: false,
  },
];

const SNIPPETS: SnippetView[] = [
  { id: 1, short: "addr", text: "12 Main Street, Erode" },
  { id: 2, short: "sig", text: "Thanks,\nAsha" },
];

const WINDOWS: WindowView[] = [
  { id: 3, title: "notes.txt — Text Editor", app: "Text Editor", active: true, minimised: false, maximised: false },
  { id: 5, title: "~/code", app: "Terminal", active: false, minimised: true, maximised: false },
];

/** The calls of one kind, in order. */
async function named(page: Page, name: Call["call"]) {
  return (await calls(page)).filter((c) => c.call === name);
}

async function serious(page: Page) {
  const r = await new AxeBuilder({ page }).analyze();
  return r.violations
    .filter((v) => v.impact === "serious" || v.impact === "critical")
    .map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`);
}

const selected = (page: Page) => page.locator('[role="option"][aria-selected="true"]');
const modeButton = (page: Page, name: string) => page.getByRole("group", { name: "Modes" }).getByRole("button", { name });

const REPLIES: Record<string, MockReply> = {
  clip_list: { ok: { items: CLIPS } },
  snippet_list: { ok: { items: SNIPPETS } },
  windows_list: { ok: { windows: WINDOWS } },
};

/** Opens the bar (empty) and switches to `mode`. */
async function openMode(page: Page, mode: string, replies: Record<string, MockReply> = {}) {
  await mount(page, "cmdbar", [{ event: "results", data: { query_id: 0, groups: [] } }], {
    replies: { ...REPLIES, ...replies },
  });
  await modeButton(page, mode).click();
  await expect(modeButton(page, mode)).toHaveAttribute("aria-pressed", "true");
}

async function setReply(page: Page, name: Call["call"], reply: MockReply) {
  await page.evaluate(([n, r]) => {
    window.__mockBridge!.replies[n as Call["call"]] = r as MockReply;
  }, [name, reply] as const);
}

// ------------------------------------------------------------- Clipboard

test("clipboard mode shows \"Don’t save from password managers\" note", async ({ page }) => {
  await openMode(page, "Clipboard");
  await expect(page.getByText("Don’t save from password managers", { exact: true })).toBeVisible();
  await expect.poll(() => named(page, "clip_list")).toEqual([{ call: "clip_list" }]);
  // Pinned first, then the rest, newest first: as the host sent them.
  await expect(page.getByRole("group", { name: "Pinned" }).getByRole("option")).toHaveText([/Meeting moved/]);
  await expect(page.getByRole("group", { name: "Recent" }).getByRole("option")).toHaveCount(3);
  // The field keeps the keyboard and searches the clipboard.
  const field = page.getByRole("combobox", { name: "Search the clipboard" });
  await expect(field).toBeFocused();
  await page.keyboard.type("ssh");
  await expect.poll(async () => (await named(page, "search_query")).at(-1)).toEqual({
    call: "search_query",
    args: { text: "ssh", mode: "clipboard" },
  });
});

test("clipboard text stays text and an image is only described", async ({ page }) => {
  await openMode(page, "Clipboard");
  await page.keyboard.press("ArrowDown");
  await expect(selected(page)).toHaveText(/<b>ssh<\/b> notes/);
  const pane = page.getByRole("complementary", { name: "Details" });
  await expect(pane).toContainText('second line <img src="http://10.0.2.2/x">');
  expect(await page.locator("#root img, #root b").count()).toBe(0);
  await page.keyboard.press("ArrowDown");
  await expect(selected(page)).toHaveText(/Image/);
  await expect(pane).toContainText("640 × 480");
});

test("clipboard: Enter copies, the menu pins and unpins", async ({ page }) => {
  await openMode(page, "Clipboard");
  await clearCalls(page);
  await page.keyboard.press("Enter");
  await expect.poll(() => named(page, "clip_copy")).toEqual([{ call: "clip_copy", args: { id: 4 } }]);
  await expect(page.getByRole("status")).toHaveText("Copied. Press Ctrl+V to paste.");
  await page.keyboard.press("Control+k");
  const menu = page.getByRole("menu", { name: "Actions" });
  await expect(menu.getByRole("menuitem")).toHaveText(["Copy", "Unpin"]);
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await expect.poll(() => named(page, "clip_pin")).toEqual([{ call: "clip_pin", args: { id: 4, on: false } }]);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Control+k");
  await expect(menu.getByRole("menuitem")).toHaveText(["Copy", "Pin"]);
  await page.keyboard.press("Escape");
  // The host sends the history again when it changes.
  await emit(page, { event: "clip", data: { items: CLIPS.slice(1) } });
  await expect(page.getByRole("option")).toHaveCount(3);
  await expect(page.getByRole("group", { name: "Pinned" })).toHaveCount(0);
});

test("golden cmdbar-clipboard", async ({ page }) => {
  await openMode(page, "Clipboard");
  await expect(page.getByRole("option")).toHaveCount(4);
  await expect(page).toHaveScreenshot("cmdbar-clipboard.png");
});

// -------------------------------------------------------------- Snippets

test("snippets: Enter copies the snippet and says how to paste", async ({ page }) => {
  await openMode(page, "Snippets");
  await expect.poll(() => named(page, "snippet_list")).toEqual([{ call: "snippet_list" }]);
  await expect(page.getByRole("option")).toHaveText([/addr/, /sig/]);
  await page.keyboard.type("si");
  await expect.poll(async () => (await named(page, "search_query")).at(-1)).toEqual({
    call: "search_query",
    args: { text: "si", mode: "snippets" },
  });
  await page.keyboard.press("ArrowDown");
  await clearCalls(page);
  await page.keyboard.press("Enter");
  await expect.poll(() => named(page, "snippet_copy")).toEqual([{ call: "snippet_copy", args: { id: 2 } }]);
  await expect(page.getByRole("status")).toHaveText("Copied. Press Ctrl+V to paste.");
});

test("snippets: create, edit and delete", async ({ page }) => {
  await openMode(page, "Snippets", { snippet_save: { ok: 3 } });
  await page.getByRole("button", { name: "New snippet" }).click();
  const form = page.getByRole("form", { name: "Snippet" });
  await expect(form.getByRole("textbox", { name: "Short name" })).toBeFocused();
  // The host is told, so Esc closes the editor first.
  await expect.poll(async () => (await named(page, "surface_menu")).at(-1)).toEqual({
    call: "surface_menu",
    args: { open: true },
  });
  await page.keyboard.type("home");
  await form.getByRole("textbox", { name: "Text" }).fill("Flat 4\n2 Lake Road");
  await clearCalls(page);
  await form.getByRole("button", { name: "Save" }).click();
  await expect.poll(() => named(page, "snippet_save")).toEqual([
    { call: "snippet_save", args: { id: null, short: "home", text: "Flat 4\n2 Lake Road" } },
  ]);
  await expect(form).toHaveCount(0);
  await expect(page.getByRole("status")).toHaveText("Snippet saved.");
  await expect.poll(() => named(page, "snippet_list")).toEqual([{ call: "snippet_list" }]);

  // Edit from the Actions menu; a refusal shows the host's words.
  await setReply(page, "snippet_save", { err: "Another snippet already has that short name." });
  await page.keyboard.press("Control+k");
  const menu = page.getByRole("menu", { name: "Actions" });
  await expect(menu.getByRole("menuitem")).toHaveText(["Paste", "Edit", "Delete", "New snippet"]);
  await menu.getByRole("menuitem", { name: "Edit" }).click();
  await expect(form.getByRole("textbox", { name: "Short name" })).toHaveValue("addr");
  await form.getByRole("textbox", { name: "Short name" }).fill("sig");
  await clearCalls(page);
  await form.getByRole("button", { name: "Save" }).click();
  await expect.poll(() => named(page, "snippet_save")).toEqual([
    { call: "snippet_save", args: { id: 1, short: "sig", text: "12 Main Street, Erode" } },
  ]);
  await expect(page.getByRole("status")).toHaveText("Another snippet already has that short name.");
  await expect(form).toBeVisible();
  // Esc closes the editor only.
  await page.keyboard.press("Escape");
  await expect(form).toHaveCount(0);
  expect(await named(page, "surface_close")).toEqual([]);

  await page.keyboard.press("Control+k");
  await clearCalls(page);
  await menu.getByRole("menuitem", { name: "Delete" }).click();
  // Delete asks first; Delete is armed a moment later.
  const ask = page.getByRole("alertdialog", { name: "Delete snippet? It can't be undone." });
  await expect(ask).toBeVisible();
  await page.waitForTimeout(700);
  await ask.getByRole("button", { name: "Delete" }).click();
  await expect.poll(() => named(page, "snippet_delete")).toEqual([{ call: "snippet_delete", args: { id: 1 } }]);
  await expect(page.getByRole("status")).toHaveText("Snippet deleted.");
  await expect(ask).toHaveCount(0);
});

test("snippets: Delete asks first, Keep it focused, Delete armed, one send", async ({ page }) => {
  await openMode(page, "Snippets");
  await expect(page.getByRole("option")).toHaveCount(2);
  const askDelete = async () => {
    await page.keyboard.press("Control+k");
    await page.getByRole("menu", { name: "Actions" }).getByRole("menuitem", { name: "Delete" }).click();
  };
  await clearCalls(page);
  await askDelete();
  const ask = page.getByRole("alertdialog", { name: "Delete snippet? It can't be undone." });
  await expect(ask).toBeVisible();
  await expect(ask).toContainText("addr");
  const keep = ask.getByRole("button", { name: "Keep it" });
  const del = ask.getByRole("button", { name: "Delete" });
  await expect(keep).toBeFocused();
  // The host lets Esc through to the page while it asks.
  await expect.poll(async () => (await named(page, "surface_menu")).at(-1)).toEqual({
    call: "surface_menu",
    args: { open: true },
  });
  // Enter on Keep it keeps it; nothing is sent by asking.
  await page.keyboard.press("Enter");
  await expect(ask).toHaveCount(0);
  await expect(page.getByRole("combobox", { name: "Search snippets" })).toBeFocused();
  expect(await named(page, "snippet_delete")).toEqual([]);
  // Nor by a click before Delete is armed. Esc is Keep it too, and
  // leaves the bar open.
  await askDelete();
  await expect(keep).toBeFocused();
  await expect(del).toHaveAttribute("aria-disabled", "true");
  await del.click({ force: true });
  expect(await named(page, "snippet_delete")).toEqual([]);
  await page.keyboard.press("Escape");
  await expect(ask).toHaveCount(0);
  expect(await named(page, "surface_close")).toEqual([]);
  // Armed: a click whose press began elsewhere still does nothing.
  await askDelete();
  await page.waitForTimeout(700);
  await expect(del).not.toHaveAttribute("aria-disabled", "true");
  await del.dispatchEvent("click", { detail: 1 });
  expect(await named(page, "snippet_delete")).toEqual([]);
  // A double-click sends one delete.
  await del.dblclick();
  await expect.poll(() => named(page, "snippet_delete")).toEqual([{ call: "snippet_delete", args: { id: 1 } }]);
  await page.waitForTimeout(200);
  expect(await named(page, "snippet_delete")).toHaveLength(1);
  // The keyboard works too (Tab to Delete, Enter), once armed.
  await clearCalls(page);
  await askDelete();
  await page.waitForTimeout(700);
  await page.keyboard.press("Tab");
  await expect(del).toBeFocused();
  await page.keyboard.press("Enter");
  await expect.poll(() => named(page, "snippet_delete")).toEqual([{ call: "snippet_delete", args: { id: 1 } }]);
  expect(await serious(page)).toEqual([]);
});

// --------------------------------------------------------------- Windows

test("windows mode close sends windows_act", async ({ page }) => {
  await openMode(page, "Windows");
  await expect.poll(() => named(page, "windows_list")).toEqual([{ call: "windows_list" }]);
  await expect(page.getByRole("option")).toHaveText([/notes\.txt — Text Editor/, /~\/code/]);
  await expect(page.getByRole("option").nth(1)).toContainText("Minimised");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Control+k");
  const menu = page.getByRole("menu", { name: "Actions" });
  await expect(menu.getByRole("menuitem")).toHaveText(["Switch to", "Maximise", "Close"]);
  await clearCalls(page);
  await menu.getByRole("menuitem", { name: "Close" }).click();
  await expect.poll(() => named(page, "windows_act")).toEqual([
    { call: "windows_act", args: { id: 5, action: "close" } },
  ]);
  // The host sends the windows again as they change.
  await emit(page, { event: "windows", data: { windows: WINDOWS.slice(0, 1) } });
  await expect(page.getByRole("option")).toHaveCount(1);
  // Enter switches to the selected window.
  await clearCalls(page);
  await page.keyboard.press("Enter");
  await expect.poll(() => named(page, "windows_act")).toEqual([
    { call: "windows_act", args: { id: 3, action: "activate" } },
  ]);
});

// --------------------------------------------------------------- AI chat

const done = (message: string, place: "device" | "cloud", change_id: string | null = null): AgentCard => ({
  kind: "done",
  message,
  place,
  change_id,
});

test("ai chat shows where tag per reply", async ({ page }) => {
  await openMode(page, "AI chat", { agent_ask: { ok: done("Brightness is now 60%.", "device") } });
  const field = page.getByRole("textbox", { name: "Ask Plutos" });
  await expect(field).toBeFocused();
  await page.keyboard.type("make the screen brighter");
  await page.keyboard.press("Enter");
  await expect.poll(() => named(page, "agent_ask")).toEqual([
    { call: "agent_ask", args: { text: "make the screen brighter" } },
  ]);
  await expect(field).toHaveValue("");
  const replies = page.locator(".turn.pikko");
  await expect(replies).toHaveCount(1);
  await expect(replies.nth(0)).toContainText("Brightness is now 60%.");
  await expect(replies.nth(0).locator(".where")).toHaveText("on this device");

  await setReply(page, "agent_ask", { ok: done("Here are three ideas.", "cloud"), delayMs: 300 });
  await page.keyboard.type("ideas for a bakery sign");
  await page.keyboard.press("Enter");
  // Neutral until agentd names the route.
  await expect(replies.nth(1).locator(".where")).toHaveText("Thinking…");
  await emit(page, { event: "agent_card", data: { kind: "working", place: "cloud" } });
  await expect(replies.nth(1).locator(".where")).toHaveText("in the cloud");
  await expect(replies.nth(1)).toContainText("Here are three ideas.");
  await expect(replies.nth(1).locator(".where")).toHaveText("in the cloud");
  // Each reply keeps its own tag.
  await expect(replies.nth(0).locator(".where")).toHaveText("on this device");
  await expect(page.locator(".turn.you")).toHaveText(["make the screen brighter", "ideas for a bakery sign"]);
});

test("ai chat sends only what is typed in it", async ({ page }) => {
  await mount(page, "cmdbar", [{ event: "results", data: { query_id: 0, groups: [] } }], {
    replies: { ...REPLIES, agent_ask: { ok: { kind: "assistant_off", safe_mode: null } } },
  });
  await page.keyboard.type("private file name");
  await modeButton(page, "Clipboard").click();
  await modeButton(page, "AI chat").click();
  // Switching modes empties the field: nothing typed elsewhere is sent.
  await expect(page.getByRole("textbox", { name: "Ask Plutos" })).toHaveValue("");
  await clearCalls(page);
  await page.keyboard.type("hi");
  await page.keyboard.press("Enter");
  await expect.poll(() => named(page, "agent_ask")).toEqual([{ call: "agent_ask", args: { text: "hi" } }]);
  // Typing in AI chat searches nothing.
  expect(await named(page, "search_query")).toEqual([]);
  await expect(page.locator(".turn.pikko")).toContainText("Plutos's assistant isn't running.");
  // Blank asks aren't sent.
  await page.keyboard.press("Enter");
  expect(await named(page, "agent_ask")).toHaveLength(1);
});

test("ai chat: an approval waits on the dock, a change can be undone", async ({ page }) => {
  const approval: AgentCard = {
    kind: "needs_approval",
    id: "00000000-0000-4000-8000-000000000001",
    summary: "Move 3 files to the Bin",
    details: ["a.txt", "b.txt", "c.txt"],
    not_run: [],
    approve_label: "Move them",
    place: "device",
  };
  await openMode(page, "AI chat", { agent_ask: { ok: approval } });
  await page.keyboard.type("tidy my desktop");
  await page.keyboard.press("Enter");
  const replies = page.locator(".turn.pikko");
  await expect(replies.nth(0)).toContainText("Move 3 files to the Bin");
  await expect(replies.nth(0)).toContainText("Plutos needs your OK first. Answer on the dock.");
  expect(await named(page, "agent_approve")).toEqual([]);

  const change = "00000000-0000-4000-8000-000000000002";
  await setReply(page, "agent_ask", { ok: done("Night light is on.", "device", change) });
  await setReply(page, "agent_undo", { ok: done("Night light is off again.", "device") });
  await page.keyboard.type("night light on");
  await page.keyboard.press("Enter");
  await replies.nth(1).getByRole("button", { name: "Undo" }).click();
  await expect.poll(() => named(page, "agent_undo")).toEqual([{ call: "agent_undo", args: { change_id: change } }]);
  await expect(replies.nth(2)).toContainText("Night light is off again.");
  await expect(replies.nth(1).getByRole("button", { name: "Undo" })).toHaveCount(0);
});

test("ai chat thread is kept while the bar is closed and opened", async ({ page }) => {
  await openMode(page, "AI chat", { agent_ask: { ok: done("Done.", "device") } });
  await page.keyboard.type("mute");
  await page.keyboard.press("Enter");
  await expect(page.locator(".turn.pikko")).toHaveCount(1);
  // Closed (the field empties and All mode comes back), then opened.
  await emit(page, { event: "results", data: { query_id: 0, groups: [] } });
  await expect(modeButton(page, "All")).toHaveAttribute("aria-pressed", "true");
  await modeButton(page, "AI chat").click();
  await expect(page.locator(".turn.you")).toHaveText(["mute"]);
  await expect(page.locator(".turn.pikko")).toHaveCount(1);
});

test("golden cmdbar-ai", async ({ page }) => {
  await openMode(page, "AI chat", { agent_ask: { ok: done("Brightness is now 60%.", "device") } });
  await page.keyboard.type("make the screen brighter");
  await page.keyboard.press("Enter");
  await expect(page.locator(".turn.pikko")).toHaveCount(1);
  await setReply(page, "agent_ask", { ok: done("Try “Fresh from 6 am”, “Erode’s morning bread” or “Warm loaves daily”.", "cloud") });
  await page.keyboard.type("ideas for a bakery sign");
  await page.keyboard.press("Enter");
  await expect(page.locator(".turn.pikko")).toHaveCount(2);
  await expect(page.locator(".turn.pikko").nth(1)).toContainText("Warm loaves");
  await expect(page).toHaveScreenshot("cmdbar-ai.png");
});

// -------------------------------------------------------------- the bar

test("axe: cmdbar modes", async ({ page }) => {
  await openMode(page, "Clipboard");
  await expect(page.getByRole("option")).toHaveCount(4);
  expect(await serious(page)).toEqual([]);
  await modeButton(page, "Snippets").click();
  await expect(page.getByRole("option")).toHaveCount(2);
  await page.getByRole("button", { name: "New snippet" }).click();
  expect(await serious(page)).toEqual([]);
  await page.keyboard.press("Escape");
  await modeButton(page, "Windows").click();
  await expect(page.getByRole("option")).toHaveCount(2);
  expect(await serious(page)).toEqual([]);
  await setReply(page, "agent_ask", { ok: done("Done.", "cloud") });
  await modeButton(page, "AI chat").click();
  await page.keyboard.type("hello");
  await page.keyboard.press("Enter");
  await expect(page.locator(".turn.pikko")).toHaveCount(1);
  expect(await serious(page)).toEqual([]);
});
