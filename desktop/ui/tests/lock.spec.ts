import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import type { Event } from "../src/gen/Event";
import type { LockAuthState } from "../src/gen/LockAuthState";
import { calls, clearCalls, emit, mount } from "./harness";

const UPDATES = "3 updates installed. Nothing needs a restart.";
const AFTER_UNLOCK = "I can do that after you unlock.";

function view(over: Partial<Extract<Event, { event: "lock_view" }>["data"]> = {}): Event {
  return {
    event: "lock_view",
    data: { time: "10:42", date: "Friday 27 November", cards: [], held: null, ...over },
  };
}

const WITH_CARDS: Event = view({
  cards: [{ kind: "updates", text: UPDATES }],
  held: "2 notifications are waiting.",
});

function auth(state: LockAuthState): Event {
  return { event: "lock_auth", data: { state } };
}

async function open(page: Page, ...events: Event[]) {
  await mount(page, "lock", events);
}

const ask = (page: Page) => page.getByRole("textbox", { name: "Ask without unlocking" });
const section = (page: Page) => page.locator('[data-part="slept"]');
const reply = (page: Page) => page.locator('[data-part="reply"]');

test("shows updates card text", async ({ page }) => {
  await open(page, WITH_CARDS);
  await expect(section(page)).toBeVisible();
  await expect(section(page).getByText("While you slept")).toBeVisible();
  await expect(section(page).locator('[data-part="slept-card"]')).toHaveText(UPDATES);
  await expect(page.locator('[data-part="date"]')).toHaveText("Friday 27 November");
  await expect(page.locator('[data-part="time"]')).toHaveText("10:42");
});

test("no cards hides the section", async ({ page }) => {
  await open(page, view());
  await expect(section(page)).toHaveCount(0);
  await expect(page.getByText("While you slept")).toHaveCount(0);
  // Cards arriving later show it, and going again hides it.
  await emit(page, WITH_CARDS);
  await expect(section(page)).toBeVisible();
  await emit(page, view());
  await expect(section(page)).toHaveCount(0);
});

test("held count only no text", async ({ page }) => {
  await open(page, view({ held: "2 notifications are waiting." }));
  const text = await page.locator("body").innerText();
  expect(text).toContain("2 notifications are waiting.");
  // The only notification wording on the page is the count sentence.
  expect(text.match(/notification/gi)).toHaveLength(1);
  // No holder for message text: no notification-like element.
  await expect(page.locator('[data-part="held"]')).toHaveText("2 notifications are waiting.");
  await emit(page, view());
  await expect(page.locator('[data-part="held"]')).toHaveCount(0);
});

test("ask refused shows after unlock words in polite live region", async ({ page }) => {
  await open(page, view());
  const live = reply(page);
  await expect(live).toHaveAttribute("aria-live", "polite");
  // The region is there before anything is said, so a screen reader hears the change.
  await expect(live).toHaveText("");
  await ask(page).fill("free up space");
  await ask(page).press("Enter");
  expect((await calls(page)).filter((c) => c.call === "lock_ask")).toEqual([
    { call: "lock_ask", args: { text: "free up space" } },
  ]);
  await expect(ask(page)).toHaveValue("");
  await emit(page, { event: "lock_reply", data: { kind: "working" } });
  await expect(live).toHaveText("Working…");
  await emit(page, { event: "lock_reply", data: { kind: "refused", message: AFTER_UNLOCK } });
  await expect(live).toHaveText(AFTER_UNLOCK);
  await emit(page, { event: "lock_reply", data: { kind: "done", message: "Playing." } });
  await expect(live).toHaveText("Playing.");
  // An empty ask sends nothing.
  await clearCalls(page);
  await ask(page).press("Enter");
  expect((await calls(page)).filter((c) => c.call === "lock_ask")).toEqual([]);
});

test("wrong password state shows words and does not move layout", async ({ page }) => {
  await open(page, WITH_CARDS);
  const parts = ['[data-part="password-slot"]', '[data-part="ask-box"]', '[data-part="time"]', '[data-part="slept"]'];
  const boxes = () =>
    Promise.all(parts.map((p) => page.locator(p).boundingBox()));
  const before = await boxes();
  await emit(page, auth({ kind: "wrong", attempts: 1 }));
  await expect(page.getByText("That password didn't work. Try again.")).toBeVisible();
  expect(await boxes()).toEqual(before);
  await emit(page, auth({ kind: "idle" }));
  await expect(page.getByText("That password didn't work. Try again.")).toHaveCount(0);
  expect(await boxes()).toEqual(before);
  for (const [state, words] of [
    [{ kind: "too_many_tries" }, "Too many tries. Wait a few minutes and try again."],
    [{ kind: "unavailable" }, "Plutos can't check passwords right now."],
  ] as const) {
    await emit(page, auth(state));
    await expect(page.getByText(words)).toBeVisible();
    expect(await boxes()).toEqual(before);
  }
});

test("caps lock warning", async ({ page }) => {
  await open(page, view());
  const caps = page.locator('[data-part="caps"]');
  await expect(caps).toHaveText("");
  await emit(page, { event: "lock_caps", data: { on: true } });
  await expect(caps).toHaveText("Caps Lock is on.");
  await emit(page, { event: "lock_caps", data: { on: false } });
  await expect(caps).toHaveText("");
});

test("tab from ask calls lock focus password", async ({ page }) => {
  await open(page, view());
  await ask(page).focus();
  await clearCalls(page);
  await page.keyboard.press("Tab");
  await expect.poll(async () => (await calls(page)).filter((c) => c.call === "lock_focus_password").length).toBe(1);
  await ask(page).focus();
  await page.keyboard.press("Shift+Tab");
  await expect.poll(async () => (await calls(page)).filter((c) => c.call === "lock_focus_password").length).toBe(2);
});

test("password slot is asked for above the ask box", async ({ page }) => {
  await open(page, view());
  await expect
    .poll(async () => (await calls(page)).some((c) => c.call === "surface_set_native_slot"))
    .toBe(true);
  const slot = (await calls(page)).filter((c) => c.call === "surface_set_native_slot").at(-1);
  const box = await page.locator('[data-part="password-slot"]').boundingBox();
  const askBox = await page.locator('[data-part="ask-box"]').boundingBox();
  expect(box).not.toBeNull();
  expect(box!.width).toBe(440);
  expect(box!.y + box!.height).toBeLessThanOrEqual(askBox!.y);
  expect(slot).toEqual({
    call: "surface_set_native_slot",
    args: { slot: "password", rect: { x: Math.round(box!.x), y: Math.round(box!.y), width: 440, height: Math.round(box!.height) } },
  });
});

test("the status line and the microphone say what is true", async ({ page }) => {
  await open(page, view());
  await expect(page.locator('[data-part="status"]')).toHaveText(
    "Locked: you can ask for music here. Alarms, timers and weather are coming.",
  );
  await expect(ask(page)).toHaveAttribute("placeholder", "Ask without unlocking: “pause the music”");
  const mic = page.getByRole("button", { name: "Voice is coming soon" });
  await expect(mic).toHaveAttribute("aria-disabled", "true");
  await clearCalls(page);
  await mic.click({ force: true });
  expect((await calls(page)).filter((c) => c.call === "lock_ask")).toEqual([]);
  // Nothing on the page says the cloud or a camera exists.
  const text = await page.locator("body").innerText();
  expect(text).not.toMatch(/cloud|camera/i);
});

test("markup in text stays text", async ({ page }) => {
  const evil = '<img src=x onerror="window.__pwned=1"><b>bold</b>';
  await open(
    page,
    view({ cards: [{ kind: "updates", text: evil }], held: evil, time: evil, date: evil }),
  );
  await emit(page, { event: "lock_reply", data: { kind: "done", message: evil } });
  await expect(reply(page)).toHaveText(evil);
  await expect(section(page).locator('[data-part="slept-card"]')).toHaveText(evil);
  expect(await page.locator("main img, main b").count()).toBe(0);
  expect(await page.evaluate(() => (window as unknown as { __pwned?: number }).__pwned)).toBeUndefined();
});

test("the page has no password input", async ({ page }) => {
  await open(page, WITH_CARDS);
  expect(await page.locator("input[type=password]").count()).toBe(0);
});

test("lock idle golden", async ({ page }) => {
  await open(page, view());
  await expect(page).toHaveScreenshot("lock-idle.png");
});

test("lock with cards golden", async ({ page }) => {
  await open(page, WITH_CARDS);
  await expect(page).toHaveScreenshot("lock-with-cards.png");
});

test("lock wrong golden", async ({ page }) => {
  await open(page, WITH_CARDS);
  await emit(page, auth({ kind: "wrong", attempts: 1 }), { event: "lock_caps", data: { on: true } });
  await expect(page).toHaveScreenshot("lock-wrong.png");
});

test("axe finds no serious or critical violations", async ({ page }) => {
  await open(page, WITH_CARDS);
  await emit(page, auth({ kind: "wrong", attempts: 1 }), { event: "lock_reply", data: { kind: "refused", message: AFTER_UNLOCK } });
  const result = await new AxeBuilder({ page }).analyze();
  const bad = result.violations.filter((v) => v.impact === "serious" || v.impact === "critical");
  expect(bad.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`)).toEqual([]);
});
