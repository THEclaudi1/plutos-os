// The shut-down dialog (Task 29, design 9.5.3, `?kind=power`): the apps
// still open after they were asked to close, what holds the computer up,
// "Shut down anyway" (armed a moment after each change) and Cancel (which
// has the focus; Esc too), "Update and shut down" when an update is ready.
// And the restart toast (9.5.2, `?kind=restart`): Now and Remind me, no
// "Tonight" yet, never the keyboard.
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import type { Call } from "../src/gen/Call";
import type { Event } from "../src/gen/Event";
import type { PowerView } from "../src/gen/PowerView";
import { calls, clearCalls, emit, mount } from "./harness";

const POWER = "?kind=power";
const RESTART = "?kind=restart";
const ARMED = 700;

const STILL_OPEN: PowerView = {
  action: "shut_down",
  ask: false,
  apps: ["TestApp", "Text Editor"],
  more: 0,
  busy: ["Firefox is downloading"],
  update: false,
};

/** The question asked first, before any app is asked to close. */
const ASK = (action: PowerView["action"]): PowerView => ({
  action,
  ask: true,
  apps: [],
  more: 0,
  busy: [],
  update: false,
});

const power = (data: PowerView): Event => ({ event: "power", data });

async function made(page: Page, name: Call["call"]) {
  return (await calls(page)).filter((c) => c.call === name);
}

async function answers(page: Page) {
  return (await calls(page)).filter((c) => c.call.startsWith("power_"));
}

async function serious(page: Page) {
  const r = await new AxeBuilder({ page }).analyze();
  return r.violations
    .filter((v) => v.impact === "serious" || v.impact === "critical")
    .map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`);
}

// Design 9.2.8: Restart, Shut down (and Log out) ask first.
test("the question asked first: its words, Cancel focused, the action armed a moment later", async ({ page }) => {
  for (const [action, title, verb] of [
    ["shut_down", "Shut down now?", "Shut down"],
    ["restart", "Restart now?", "Restart"],
    ["log_out", "Log out now?", "Log out"],
  ] as const) {
    await mount(page, "dialog", [power(ASK(action))], { query: POWER });
    const dialog = page.getByRole("alertdialog", { name: title });
    await expect(dialog).toBeVisible();
    await expect(
      dialog.getByText("Plutos asks each app to close first. Apps with unsaved work can ask you to save it."),
    ).toBeVisible();
    await expect(dialog.getByRole("button")).toHaveText(["Cancel", verb]);
    await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
    await clearCalls(page);
    const go = dialog.getByRole("button", { name: verb, exact: true });
    await expect(go).toHaveAttribute("aria-disabled", "true");
    await page.keyboard.press("Tab");
    await expect(go).toBeFocused();
    await page.keyboard.press("Enter");
    expect(await answers(page)).toEqual([]);
    await page.waitForTimeout(ARMED);
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    expect(await answers(page)).toEqual([{ call: "power_confirm" }]);
  }
  // Esc, or Enter on Cancel, cancels at once.
  await mount(page, "dialog", [power(ASK("restart"))], { query: POWER });
  await clearCalls(page);
  await page.keyboard.press("Enter");
  expect(await answers(page)).toEqual([{ call: "power_cancel" }]);
  await mount(page, "dialog", [power(ASK("restart"))], { query: POWER });
  await clearCalls(page);
  await page.keyboard.press("Escape");
  expect(await answers(page)).toEqual([{ call: "power_cancel" }]);
});

test("after the question, the list takes the focus back to Cancel", async ({ page }) => {
  await mount(page, "dialog", [power(ASK("shut_down"))], { query: POWER });
  await page.keyboard.press("Tab");
  await emit(page, power(STILL_OPEN));
  await expect(page.getByRole("alertdialog", { name: "These apps are still open" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Cancel" })).toBeFocused();
});

test("more than eight apps: the rest are counted", async ({ page }) => {
  const apps = Array.from({ length: 8 }, (_, i) => `App ${i + 1}`);
  await mount(page, "dialog", [power({ ...STILL_OPEN, apps, more: 3 })], { query: POWER });
  const list = page.getByRole("list", { name: "Apps still open" }).getByRole("listitem");
  await expect(list).toHaveCount(9);
  await expect(list.last()).toHaveText("and 3 more");
});

test("golden power-ask", async ({ page }) => {
  await mount(page, "dialog", [power(ASK("shut_down"))], { query: POWER });
  await page.waitForTimeout(ARMED);
  await expect(page.getByRole("button", { name: "Shut down", exact: true })).not.toHaveAttribute(
    "aria-disabled",
    "true",
  );
  await expect(page).toHaveScreenshot("power-ask.png");
});

test("axe: the question", async ({ page }) => {
  await mount(page, "dialog", [power(ASK("log_out"))], { query: POWER });
  await expect(page.getByRole("alertdialog")).toBeVisible();
  expect(await serious(page)).toEqual([]);
});

test("the dialog lists the apps still open and what is busy", async ({ page }) => {
  await mount(page, "dialog", [power(STILL_OPEN)], { query: POWER });
  const dialog = page.getByRole("alertdialog", { name: "These apps are still open" });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("list", { name: "Apps still open" }).getByRole("listitem")).toHaveText([
    "TestApp",
    "Text Editor",
  ]);
  await expect(dialog.getByRole("list", { name: "Busy now" }).getByRole("listitem")).toHaveText([
    "Firefox is downloading",
  ]);
  await expect(dialog.getByRole("button")).toHaveText(["Cancel", "Shut down anyway"]);
  // Clicks land on the card only.
  await expect
    .poll(async () => {
      const last = (await made(page, "surface_set_input_rects")).at(-1);
      return last?.call === "surface_set_input_rects" ? last.args.rects.length : -1;
    })
    .toBe(1);
  const box = await dialog.boundingBox();
  const last = (await made(page, "surface_set_input_rects")).at(-1);
  expect(last?.call === "surface_set_input_rects" && last.args.rects[0]).toEqual({
    x: Math.floor(box!.x),
    y: Math.floor(box!.y),
    width: Math.ceil(box!.width),
    height: Math.ceil(box!.height),
  });
});

test("still-open dialog keyboard flow", async ({ page }) => {
  await mount(page, "dialog", [power(STILL_OPEN)], { query: POWER });
  const dialog = page.getByRole("alertdialog");
  const cancel = dialog.getByRole("button", { name: "Cancel" });
  const anyway = dialog.getByRole("button", { name: "Shut down anyway" });
  // Cancel has the focus: a key typed for another window only cancels.
  await expect(cancel).toBeFocused();
  await clearCalls(page);
  await page.keyboard.press("Tab");
  await expect(anyway).toBeFocused();
  // Not yet armed: Enter does nothing, and says so by looking unavailable.
  await expect(anyway).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.press("Enter");
  expect(await answers(page)).toEqual([]);
  await page.waitForTimeout(ARMED);
  await expect(anyway).not.toHaveAttribute("aria-disabled", "true");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Space");
  expect(await answers(page)).toEqual([{ call: "power_confirm" }]);

  // Shift+Tab back to Cancel; Enter cancels.
  await mount(page, "dialog", [power(STILL_OPEN)], { query: POWER });
  await clearCalls(page);
  await page.keyboard.press("Tab");
  await page.keyboard.press("Shift+Tab");
  await expect(page.getByRole("button", { name: "Cancel" })).toBeFocused();
  await page.keyboard.press("Enter");
  expect(await answers(page)).toEqual([{ call: "power_cancel" }]);

  // Esc is Cancel, at once (nothing to arm).
  await mount(page, "dialog", [power(STILL_OPEN)], { query: POWER });
  await clearCalls(page);
  await page.keyboard.press("Escape");
  expect(await answers(page)).toEqual([{ call: "power_cancel" }]);
});

test("a click counts only on the dialog as it was shown", async ({ page }) => {
  await mount(page, "dialog", [power(STILL_OPEN)], { query: POWER });
  await page.waitForTimeout(ARMED);
  await clearCalls(page);
  const anyway = page.getByRole("button", { name: "Shut down anyway" });
  const box = (await anyway.boundingBox())!;
  // The press starts, then the list changes under it (an app closed).
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await emit(page, power({ ...STILL_OPEN, apps: ["TestApp"] }));
  await page.mouse.up();
  expect(await answers(page)).toEqual([]);
  // Armed again after the change; a whole click works, once.
  await page.waitForTimeout(ARMED);
  await anyway.dblclick();
  expect(await answers(page)).toEqual([{ call: "power_confirm" }]);
});

test("a refused answer can be given again, in the host's words", async ({ page }) => {
  await mount(page, "dialog", [power(STILL_OPEN)], { query: POWER, replies: { power_confirm: { err: "Wait a moment, then try again." } } });
  await page.waitForTimeout(ARMED);
  await clearCalls(page);
  await page.getByRole("button", { name: "Shut down anyway" }).click();
  await expect(page.getByRole("alert")).toHaveText("Wait a moment, then try again.");
  await page.getByRole("button", { name: "Shut down anyway" }).click();
  expect(await answers(page)).toEqual([{ call: "power_confirm" }, { call: "power_confirm" }]);
});

test("an update ready offers Update and shut down; restart and log out read their own words", async ({ page }) => {
  await mount(page, "dialog", [power({ ...STILL_OPEN, apps: [], busy: [], update: true })], { query: POWER });
  const dialog = page.getByRole("alertdialog", { name: "Before you shut down" });
  await expect(dialog.getByText("An update is ready to install.")).toBeVisible();
  // Shutting down to update restarts first: the button says so.
  await expect(dialog.getByRole("button")).toHaveText([
    "Cancel",
    "Shut down without updating",
    "Update and shut down (restarts to install first)",
  ]);
  await page.waitForTimeout(ARMED);
  await clearCalls(page);
  await dialog.getByRole("button", { name: "Update and shut down (restarts to install first)" }).click();
  // One answer per dialog: the other button now does nothing (forced:
  // Playwright would wait for it to look available).
  await dialog.getByRole("button", { name: "Shut down without updating" }).click({ force: true });
  expect(await answers(page)).toEqual([{ call: "power_update_and", args: { action: "shut_down" } }]);

  await mount(page, "dialog", [power({ ...STILL_OPEN, action: "restart", apps: ["TestApp"], busy: [], update: true })], { query: POWER });
  await expect(page.getByRole("alertdialog").getByRole("button")).toHaveText([
    "Cancel",
    "Restart anyway",
    "Update and restart",
  ]);
  await mount(page, "dialog", [power({ ...STILL_OPEN, action: "log_out", apps: ["TestApp"], busy: [], update: false })], { query: POWER });
  await expect(page.getByRole("alertdialog").getByRole("button")).toHaveText(["Cancel", "Log out anyway"]);
});

test("app names and busy lines are text, never markup", async ({ page }) => {
  const odd = '<b>x</b><img src="http://10.0.2.2/x">';
  await mount(page, "dialog", [power({ ...STILL_OPEN, apps: [odd], busy: [`${odd} is busy`] })], { query: POWER });
  await expect(page.getByText(odd, { exact: true })).toBeVisible();
  await expect(page.getByText(`${odd} is busy`)).toBeVisible();
  expect(await page.locator(".card img, .card b").count()).toBe(0);
  // The other dialogs' events don't change it.
  await emit(page, { event: "toast", data: { text: "1 window moved" } });
  await expect(page.getByRole("status")).toHaveCount(0);
});

test("golden power-still-open", async ({ page }) => {
  await mount(page, "dialog", [power(STILL_OPEN)], { query: POWER });
  await page.waitForTimeout(ARMED);
  await expect(page.getByRole("button", { name: "Shut down anyway" })).not.toHaveAttribute("aria-disabled", "true");
  await expect(page).toHaveScreenshot("power-still-open.png");
});

test("axe: the shut-down dialog", async ({ page }) => {
  await mount(page, "dialog", [power({ ...STILL_OPEN, update: true })], { query: POWER });
  await expect(page.getByRole("alertdialog")).toBeVisible();
  expect(await serious(page)).toEqual([]);
});

// --------------------------------------------------- the restart toast

test("restart toast has no Tonight button", async ({ page }) => {
  await mount(page, "dialog", [], { query: RESTART });
  const toast = page.getByRole("status", { name: "Restart to finish updating" });
  await expect(toast).toBeVisible();
  await expect(toast.getByRole("button")).toHaveText(["Now", "Remind me"]);
  await expect(page.getByText(/tonight/i)).toHaveCount(0);
  // It never takes the focus (the host gives it no keyboard either).
  expect(await page.evaluate(() => document.activeElement === document.body)).toBe(true);
});

test("restart toast: Now waits a moment and goes once; Remind me at once", async ({ page }) => {
  await mount(page, "dialog", [], { query: RESTART });
  await clearCalls(page);
  const now = page.getByRole("button", { name: "Now" });
  // Too soon (forced: Playwright would wait for it to look available).
  await now.click({ force: true });
  expect(await answers(page)).toEqual([]);
  await page.waitForTimeout(ARMED);
  await now.dblclick();
  await page.getByRole("button", { name: "Remind me" }).click({ force: true });
  expect(await answers(page)).toEqual([{ call: "power_restart_toast", args: { choice: "now" } }]);

  await mount(page, "dialog", [], { query: RESTART });
  await clearCalls(page);
  await page.getByRole("button", { name: "Remind me" }).dblclick();
  expect(await answers(page)).toEqual([{ call: "power_restart_toast", args: { choice: "remind_me" } }]);
  // Esc on it does nothing: it has no keyboard and asks nothing.
  await page.keyboard.press("Escape");
  expect((await calls(page)).filter((c) => c.call !== "power_restart_toast")).toEqual([]);
});

test("golden restart-toast", async ({ page }) => {
  await mount(page, "dialog", [], { query: RESTART });
  await page.waitForTimeout(ARMED);
  await expect(page.getByRole("button", { name: "Now" })).not.toHaveAttribute("aria-disabled", "true");
  await expect(page).toHaveScreenshot("restart-toast.png");
});

test("axe: the restart toast", async ({ page }) => {
  await mount(page, "dialog", [], { query: RESTART });
  await expect(page.getByRole("status")).toBeVisible();
  expect(await serious(page)).toEqual([]);
});
