import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import type { Event } from "../src/gen/Event";
import { calls as allCalls, clearCalls, emit, mount, rawCalls } from "./harness";

const HEADLINE = "Plutos is using your computer";

function bar(kind: string, step = "Opening Files", text = HEADLINE): Event {
  return { event: "cc_bar", data: { kind, text, step } };
}

async function open(page: Page, ...events: Event[]) {
  await mount(page, "ccbar", events);
}

/** The calls that act on the session (the page also reports its clickable area). */
async function calls(page: Page) {
  return (await allCalls(page)).filter((c) => c.call.startsWith("cc_"));
}

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });

test("working shows step and both buttons", async ({ page }) => {
  await open(page, bar("working"));
  await expect(page.getByText(HEADLINE)).toBeVisible();
  await expect(page.getByText("Opening Files")).toBeVisible();
  await expect(button(page, "Pause")).toBeVisible();
  await expect(button(page, "Stop")).toBeVisible();
  await expect(button(page, "Resume")).toHaveCount(0);
  await clearCalls(page);
  await button(page, "Pause").click();
  expect(await calls(page)).toEqual([{ call: "cc_pause" }]);
  await clearCalls(page);
  await button(page, "Stop").click();
  expect(await calls(page)).toEqual([{ call: "cc_stop" }]);
});

test("the bar is 40 px tall and the step follows the host", async ({ page }) => {
  await open(page, bar("working", "Opening Files"));
  const box = await page.getByRole("group", { name: "Computer control" }).boundingBox();
  expect(box?.height).toBe(40);
  await emit(page, bar("working", "Typing a name"));
  await expect(page.getByText("Typing a name")).toBeVisible();
  await expect(page.getByText("Opening Files")).toHaveCount(0);
});

test("paused swaps Pause for Resume and focuses Resume", async ({ page }) => {
  await open(page, bar("working"));
  await emit(page, bar("paused", "Paused"));
  await expect(button(page, "Resume")).toBeVisible();
  await expect(button(page, "Pause")).toHaveCount(0);
  await expect(button(page, "Resume")).toBeFocused();
  await clearCalls(page);
  await button(page, "Resume").click();
  expect(await calls(page)).toEqual([{ call: "cc_resume" }]);
});

test("esc_while_paused_calls_cc_stop", async ({ page }) => {
  await open(page, bar("paused", "Paused"));
  // The page's effects have run once Resume holds the focus.
  await expect(button(page, "Resume")).toBeFocused();
  await clearCalls(page);
  await page.keyboard.press("Escape");
  await expect.poll(() => calls(page)).toEqual([{ call: "cc_stop" }]);
});

test("esc_while_working_does_nothing", async ({ page }) => {
  await open(page, bar("working"));
  await clearCalls(page);
  await page.keyboard.press("Escape");
  expect(await calls(page)).toEqual([]);
  // Nor after a pause that was resumed.
  await emit(page, bar("paused", "Paused"));
  await emit(page, bar("working"));
  await clearCalls(page);
  await page.keyboard.press("Escape");
  expect(await calls(page)).toEqual([]);
});

test("needs_you_shows_text_and_resume", async ({ page }) => {
  await open(page, bar("needs_you", "", "Plutos needs you to sign in"));
  await expect(page.getByText("Plutos needs you to sign in")).toBeVisible();
  await expect(page.getByText(HEADLINE)).toHaveCount(0);
  await expect(button(page, "Resume")).toBeVisible();
  await expect(button(page, "Pause")).toHaveCount(0);
  await clearCalls(page);
  await button(page, "Resume").click();
  expect(await calls(page)).toEqual([{ call: "cc_resume" }]);
  // Esc is only for a paused session.
  await clearCalls(page);
  await page.keyboard.press("Escape");
  expect(await calls(page)).toEqual([]);
});

test("the bar text is a polite live region", async ({ page }) => {
  await open(page, bar("working"));
  const live = page.getByRole("status");
  await expect(live).toHaveAttribute("aria-live", "polite");
  await expect(live).toContainText(HEADLINE);
  await expect(live).toContainText("Opening Files");
});

test("outside text stays text", async ({ page }) => {
  await open(page, bar("working", "<img src=x onerror=alert(1)> & more"));
  await expect(page.getByText("<img src=x onerror=alert(1)> & more")).toBeVisible();
  await expect(page.locator("img[src='x']")).toHaveCount(0);
});

test("only the pill takes clicks", async ({ page }) => {
  await open(page, bar("working"));
  await expect.poll(async () => (await rawCalls(page)).filter((c) => c.call === "surface_set_input_rects").length).toBeGreaterThan(0);
  const sent = (await rawCalls(page)).filter((c) => c.call === "surface_set_input_rects");
  const last = sent[sent.length - 1]!;
  if (last.call !== "surface_set_input_rects") throw new Error("unreachable");
  expect(last.args.rects).toHaveLength(1);
  expect(last.args.rects[0]!.height).toBe(40);
  expect(last.args.rects[0]!.width).toBeGreaterThan(200);
});

test("golden ccbar-working", async ({ page }) => {
  await open(page, bar("working"));
  await expect(page.getByRole("group", { name: "Computer control" })).toHaveScreenshot("ccbar-working.png");
});

test("golden ccbar-paused", async ({ page }) => {
  await open(page, bar("paused", "Paused"));
  await expect(page.getByRole("group", { name: "Computer control" })).toHaveScreenshot("ccbar-paused.png");
});

test("axe: no serious or critical violations", async ({ page }) => {
  const serious = async () => {
    const r = await new AxeBuilder({ page }).analyze();
    return r.violations
      .filter((v) => v.impact === "serious" || v.impact === "critical")
      .map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`);
  };
  await open(page, bar("working"));
  expect(await serious()).toEqual([]);
  await emit(page, bar("paused", "Paused"));
  expect(await serious()).toEqual([]);
  await emit(page, bar("needs_you", "", "Plutos needs you to sign in"));
  expect(await serious()).toEqual([]);
});
