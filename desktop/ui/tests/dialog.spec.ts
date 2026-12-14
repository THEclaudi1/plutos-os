// The dialog surface's first-plug card (Task 25, design 9.2.12): the
// question, its three answers for the monitor it was given, then left or
// right and the main display. Esc closes it without an answer. And the
// unplug toast (Task 26, `?kind=toast`): its words, Dismiss only, never
// the keyboard.
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import type { Call } from "../src/gen/Call";
import type { FirstPlugView } from "../src/gen/FirstPlugView";
import { calls, clearCalls, emit, mount } from "./harness";

const QUESTION = "Extend, mirror or use only the monitor?";
const DELL: FirstPlugView = { head: "DP-1", label: "DELL U2720Q", side: "right", main: false };

function plug(view: FirstPlugView = DELL) {
  return { event: "first_plug", data: view } as const;
}

async function made(page: Page, name: Call["call"]) {
  return (await calls(page)).filter((c) => c.call === name);
}

async function serious(page: Page) {
  const r = await new AxeBuilder({ page }).analyze();
  return r.violations
    .filter((v) => v.impact === "serious" || v.impact === "critical")
    .map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`);
}

test("the card asks about its monitor, and only the card takes clicks", async ({ page }) => {
  await mount(page, "dialog", [plug()]);
  const card = page.getByRole("dialog", { name: QUESTION });
  await expect(card).toBeVisible();
  await expect(card.getByRole("heading", { name: QUESTION })).toBeFocused();
  await expect(card.getByText("DELL U2720Q")).toBeVisible();
  for (const name of ["Extend", "Mirror", "Use only the monitor"]) {
    await expect(card.getByRole("button", { name })).toBeVisible();
  }
  // Its rectangle, not the whole surface.
  await expect
    .poll(async () => {
      const rects = await made(page, "surface_set_input_rects");
      const last = rects.at(-1);
      return last?.call === "surface_set_input_rects" ? last.args.rects.length : -1;
    })
    .toBe(1);
  const box = await card.boundingBox();
  const rects = await made(page, "surface_set_input_rects");
  const last = rects.at(-1);
  expect(last?.call === "surface_set_input_rects" && last.args.rects[0]).toEqual({
    x: Math.floor(box!.x),
    y: Math.floor(box!.y),
    width: Math.ceil(box!.width),
    height: Math.ceil(box!.height),
  });
});

test("each answer names the monitor the card was given", async ({ page }) => {
  for (const [name, choice] of [
    ["Mirror", "mirror"],
    ["Use only the monitor", "only_monitor"],
  ] as const) {
    await mount(page, "dialog", [plug()]);
    await page.getByRole("button", { name }).click();
    expect(await made(page, "displays_choose")).toEqual([
      { call: "displays_choose", args: { head: "DP-1", choice } },
    ]);
  }
});

test("Extend, then left or right, the main display and Done", async ({ page }) => {
  await mount(page, "dialog", [plug()]);
  await page.getByRole("button", { name: "Extend" }).click();
  expect(await made(page, "displays_choose")).toEqual([
    { call: "displays_choose", args: { head: "DP-1", choice: "extend" } },
  ]);
  const card = page.getByRole("dialog");
  await expect(card.getByRole("heading", { name: "Your desktop now extends to the monitor." })).toBeFocused();
  const sides = card.getByRole("radiogroup", { name: "Where the monitor is" });
  await expect(sides.getByRole("radio", { name: "Monitor is on the right" })).toBeChecked();
  await sides.getByRole("radio", { name: "Monitor is on the left" }).click();
  expect(await made(page, "displays_side")).toEqual([{ call: "displays_side", args: { head: "DP-1", side: "left" } }]);
  // The host says what changed.
  await emit(page, plug({ ...DELL, side: "left" }));
  await expect(sides.getByRole("radio", { name: "Monitor is on the left" })).toBeChecked();
  await card.getByRole("button", { name: "Make monitor the main display" }).click();
  expect(await made(page, "displays_make_main")).toEqual([{ call: "displays_make_main", args: { head: "DP-1" } }]);
  await emit(page, plug({ ...DELL, side: "left", main: true }));
  await expect(card.getByRole("status")).toHaveText("Main display");
  await expect(card.getByRole("button", { name: "Make monitor the main display" })).toHaveCount(0);
  await clearCalls(page);
  await card.getByRole("button", { name: "Done" }).click();
  expect(await calls(page)).toEqual([{ call: "surface_close" }]);
});

test("Esc closes the card without an answer", async ({ page }) => {
  await mount(page, "dialog", [plug()]);
  await expect(page.getByRole("heading", { name: QUESTION })).toBeFocused();
  await clearCalls(page);
  await page.keyboard.press("Escape");
  expect(await calls(page)).toEqual([{ call: "surface_close" }]);
  // Even with a button focused.
  await page.getByRole("button", { name: "Mirror" }).focus();
  await clearCalls(page);
  await page.keyboard.press("Escape");
  expect(await calls(page)).toEqual([{ call: "surface_close" }]);
});

test("a double click sends one answer, and a refusal shows in plain words", async ({ page }) => {
  await mount(page, "dialog", [plug()], {
    replies: { displays_choose: { err: "That screen isn't connected any more.", delayMs: 300 } },
  });
  await page.getByRole("button", { name: "Mirror" }).dblclick();
  await expect(page.getByRole("alert")).toHaveText("That screen isn't connected any more.");
  expect(await made(page, "displays_choose")).toHaveLength(1);
  // Still asking: nothing was answered.
  await expect(page.getByRole("heading", { name: QUESTION })).toBeVisible();
});

test("the monitor's name is text, never markup", async ({ page }) => {
  await mount(page, "dialog", [plug({ ...DELL, label: '<b>x</b><img src="http://10.0.2.2/x">' })]);
  await expect(page.getByText('<b>x</b><img src="http://10.0.2.2/x">')).toBeVisible();
  expect(await page.locator(".card img, .card b").count()).toBe(0);
});

test("golden firstplug", async ({ page }) => {
  await mount(page, "dialog", [plug()]);
  await expect(page.getByRole("heading", { name: QUESTION })).toBeVisible();
  await expect(page).toHaveScreenshot("firstplug.png");
});

test("axe: first-plug card, both steps", async ({ page }) => {
  await mount(page, "dialog", [plug()]);
  await expect(page.getByRole("heading", { name: QUESTION })).toBeVisible();
  expect(await serious(page)).toEqual([]);
  await page.getByRole("button", { name: "Extend" }).click();
  await expect(page.getByRole("radiogroup")).toBeVisible();
  expect(await serious(page)).toEqual([]);
});

// ------------------------------------------------------------ the toast

const TOAST = "?kind=toast";
function toast(text: string) {
  return { event: "toast", data: { text } } as const;
}

test("the toast says where the windows went, and Dismiss closes it", async ({ page }) => {
  await mount(page, "dialog", [toast("3 windows moved to the laptop screen")], { query: TOAST });
  const status = page.getByRole("status", { name: "3 windows moved to the laptop screen" });
  await expect(status).toBeVisible();
  // Dismiss only: no Undo yet.
  await expect(status.getByRole("button")).toHaveText(["Dismiss"]);
  // It never takes focus (the host gives it no keyboard either).
  expect(await page.evaluate(() => document.activeElement === document.body)).toBe(true);
  // Clicks land on the toast only.
  await expect
    .poll(async () => {
      const rects = await made(page, "surface_set_input_rects");
      const last = rects.at(-1);
      return last?.call === "surface_set_input_rects" ? last.args.rects.length : -1;
    })
    .toBe(1);
  const box = await status.boundingBox();
  const last = (await made(page, "surface_set_input_rects")).at(-1);
  expect(last?.call === "surface_set_input_rects" && last.args.rects[0]).toEqual({
    x: Math.floor(box!.x),
    y: Math.floor(box!.y),
    width: Math.ceil(box!.width),
    height: Math.ceil(box!.height),
  });
  await clearCalls(page);
  await status.getByRole("button", { name: "Dismiss" }).dblclick();
  expect(await calls(page)).toEqual([{ call: "surface_close" }]);
});

test("the toast's words are text, and a first-plug event doesn't turn it into a card", async ({ page }) => {
  const odd = '1 window moved to the <b>x</b><img src="http://10.0.2.2/x">';
  await mount(page, "dialog", [toast(odd), plug()], { query: TOAST });
  await expect(page.getByText(odd)).toBeVisible();
  expect(await page.locator(".toast img, .toast b").count()).toBe(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  // Nor does a card page show a toast.
  await mount(page, "dialog", [plug(), toast("2 windows moved to the laptop screen")]);
  await expect(page.getByRole("heading", { name: QUESTION })).toBeVisible();
  await expect(page.getByRole("status")).toHaveCount(0);
});

test("golden toast", async ({ page }) => {
  await mount(page, "dialog", [toast("3 windows moved to the laptop screen")], { query: TOAST });
  await expect(page.getByRole("status")).toBeVisible();
  await expect(page).toHaveScreenshot("toast.png");
});

test("axe: the toast", async ({ page }) => {
  await mount(page, "dialog", [toast("1 window moved to the DELL U2720Q")], { query: TOAST });
  await expect(page.getByRole("status")).toBeVisible();
  expect(await serious(page)).toEqual([]);
});
