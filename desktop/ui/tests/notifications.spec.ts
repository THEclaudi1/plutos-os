import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import type { AppGroup } from "../src/gen/AppGroup";
import type { Call } from "../src/gen/Call";
import type { Event } from "../src/gen/Event";
import type { NotificationView } from "../src/gen/NotificationView";
import { calls, clearCalls, emit, mount } from "./harness";

// Outside text, exactly as an app might send it: markup and an image that
// would reach the network if anything interpreted it.
const HOSTILE = '<b>x</b><img src="http://10.0.2.2/x">';

const MAIL: NotificationView = {
  id: 4,
  app: "Mail",
  summary: "New mail from Asha",
  body: "Lunch at 1?\nBring the slides.",
  actions: [
    { action: "archive", label: "Archive" },
    { action: "reply", label: "Reply" },
  ],
  clickable: true,
};
const FILES: NotificationView = {
  id: 5,
  app: "Files",
  summary: "Copied 3 files",
  body: "To Documents",
  actions: [],
  clickable: false,
};
const UPDATES: NotificationView = {
  id: 6,
  app: "Software Updates",
  summary: "Plutos was updated",
  body: "Log out and in to finish.",
  actions: [{ action: "later", label: "Later" }],
  clickable: false,
};
const HISTORY: AppGroup[] = [
  { app: "Mail", notifications: [MAIL, { ...MAIL, id: 2, summary: "Weekly report", body: "Attached.", actions: [] }] },
  { app: "Files", notifications: [FILES] },
];

const banners = (data: NotificationView[]): Event => ({ event: "banners", data });
const history = (data: AppGroup[]): Event => ({ event: "history", data });

const made = async (page: Page, name: Call["call"]) => (await calls(page)).filter((c) => c.call === name);

async function serious(page: Page) {
  const r = await new AxeBuilder({ page }).analyze();
  return r.violations
    .filter((v) => v.impact === "serious" || v.impact === "critical")
    .map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`);
}

// ------------------------------------------------------------------ banners

test("body markup renders literally", async ({ page }) => {
  await mount(page, "banners", [banners([{ ...MAIL, summary: "<i>Hi</i> &amp; bye", body: HOSTILE }])]);
  const banner = page.getByRole("article").first();
  await expect(banner).toBeVisible();
  // The DOM text is the raw string: nothing was parsed as markup.
  expect(await banner.locator(".body").evaluate((el) => el.textContent)).toBe(HOSTILE);
  expect(await banner.locator(".summary").evaluate((el) => el.textContent)).toBe("<i>Hi</i> &amp; bye");
  // Zero img elements in the surface (the harness's wallpaper is outside #root).
  await expect(page.locator("#root img")).toHaveCount(0);
  await expect(page.locator("#root b, #root i")).toHaveCount(0);
  // The same in history.
  await page.goto("about:blank");
  await mount(page, "history", [history([{ app: "Mail", notifications: [{ ...MAIL, body: HOSTILE }] }])]);
  await expect(page.locator(".body").first()).toHaveText(HOSTILE);
  await expect(page.locator("#root img")).toHaveCount(0);
});

test("body keeps its line breaks as text", async ({ page }) => {
  await mount(page, "banners", [banners([MAIL])]);
  const body = page.locator(".body").first();
  await expect(body).toHaveCSS("white-space", "pre-line");
  expect(await body.evaluate((el) => el.childNodes.length === 1 && el.firstChild?.nodeType === Node.TEXT_NODE)).toBe(true);
  expect(await body.evaluate((el) => el.textContent)).toBe("Lunch at 1?\nBring the slides.");
  // Two lines on screen.
  expect(await body.evaluate((el) => el.getClientRects()[0]!.height > 30)).toBe(true);
});

test("action buttons call notify_action with key", async ({ page }) => {
  await mount(page, "banners", [banners([MAIL, FILES])]);
  await clearCalls(page);
  await page.getByRole("button", { name: "Archive" }).click();
  await expect.poll(() => made(page, "notify_action")).toEqual([{ call: "notify_action", args: { id: 4, action: "archive" } }]);
  // A click on the notification itself is its app's default action.
  await clearCalls(page);
  await page.getByRole("button", { name: /^New mail from Asha/ }).click();
  await expect.poll(() => made(page, "notify_action")).toEqual([{ call: "notify_action", args: { id: 4, action: "default" } }]);
  // Without a default action the notification isn't a button.
  await expect(page.getByRole("button", { name: /^Copied 3 files/ })).toHaveCount(0);
  // Dismiss.
  await clearCalls(page);
  await page.getByRole("button", { name: "Dismiss Copied 3 files" }).click();
  await expect.poll(() => made(page, "notify_dismiss")).toEqual([{ call: "notify_dismiss", args: { id: 5 } }]);
});

test("banners: at most three, oldest first, in a status region", async ({ page }) => {
  await mount(page, "banners", [banners([MAIL, FILES, UPDATES])]);
  const region = page.getByRole("status", { name: "Notifications" });
  await expect(region).toBeVisible();
  await expect(region.getByRole("article")).toHaveCount(3);
  await expect(region.getByRole("article").nth(0)).toContainText("New mail from Asha");
  await expect(region.getByRole("article").nth(2)).toContainText("Plutos was updated");
  // Gone from the host's list: gone from the screen.
  await emit(page, banners([UPDATES]));
  await expect(region.getByRole("article")).toHaveCount(1);
});

test("banners take clicks only on the cards", async ({ page }) => {
  await mount(page, "banners", [banners([MAIL, FILES])]);
  await expect(page.getByRole("article")).toHaveCount(2);
  await expect
    .poll(async () => {
      const rects = (await made(page, "surface_set_input_rects")).at(-1);
      return rects?.call === "surface_set_input_rects" ? rects.args.rects.length : -1;
    })
    .toBe(2);
  const last = (await made(page, "surface_set_input_rects")).at(-1)!;
  // Where the card rests once it has slid in.
  await page
    .getByRole("article")
    .first()
    .evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
  const box = await page.getByRole("article").first().boundingBox();
  if (last.call !== "surface_set_input_rects" || !box) throw new Error("no rects");
  expect(last.args.rects[0]).toEqual({
    x: Math.floor(box.x),
    y: Math.floor(box.y),
    width: Math.ceil(box.width),
    height: Math.ceil(box.height),
  });
  // The surface is as tall as the cards need.
  await expect.poll(async () => (await made(page, "surface_request_height")).length).toBeGreaterThan(0);
});

test("golden banners-3", async ({ page }) => {
  await mount(page, "banners", [banners([MAIL, FILES, UPDATES])]);
  await expect(page.getByRole("article")).toHaveCount(3);
  await expect(page).toHaveScreenshot("banners-3.png");
});

test("axe: banners", async ({ page }) => {
  await mount(page, "banners", [banners([MAIL, FILES, UPDATES])]);
  await expect(page.getByRole("article")).toHaveCount(3);
  expect(await serious(page)).toEqual([]);
});

// ------------------------------------------------------------------ history

test("history is grouped by app", async ({ page }) => {
  await mount(page, "history", [history(HISTORY)]);
  const panel = page.getByRole("dialog", { name: "Notifications" });
  await expect(panel).toBeVisible();
  const mail = panel.getByRole("region", { name: "Mail" });
  await expect(mail.getByRole("article")).toHaveCount(2);
  await expect(panel.getByRole("region", { name: "Files" }).getByRole("article")).toHaveCount(1);
  await clearCalls(page);
  await mail.getByRole("button", { name: "Archive" }).click();
  await expect.poll(() => made(page, "notify_action")).toEqual([{ call: "notify_action", args: { id: 4, action: "archive" } }]);
  await clearCalls(page);
  await panel.getByRole("button", { name: "Dismiss Weekly report" }).click();
  await expect.poll(() => made(page, "notify_dismiss")).toEqual([{ call: "notify_dismiss", args: { id: 2 } }]);
});

test("clear all", async ({ page }) => {
  await mount(page, "history", [history(HISTORY)]);
  await clearCalls(page);
  await page.getByRole("button", { name: "Clear all" }).click();
  await expect.poll(() => made(page, "notify_clear_all")).toEqual([{ call: "notify_clear_all" }]);
  await expect(page.getByRole("article")).toHaveCount(0);
  await expect(page.getByText("No notifications")).toBeVisible();
  // Nothing left to clear: no button.
  await expect(page.getByRole("button", { name: "Clear all" })).toHaveCount(0);
  // A refusal puts the list back and says why.
  await page.goto("about:blank");
  await mount(page, "history", [history(HISTORY)], { replies: { notify_clear_all: { err: "Plutos couldn't clear them." } } });
  await page.getByRole("button", { name: "Clear all" }).click();
  await expect(page.getByRole("status")).toHaveText("Plutos couldn't clear them.");
  await expect(page.getByRole("article")).toHaveCount(3);
});

test("a refused dismiss puts the notification back", async ({ page }) => {
  await mount(page, "history", [history(HISTORY)], { replies: { notify_dismiss: { err: "That notification is gone." } } });
  await expect(page.getByRole("article")).toHaveCount(3);
  await page.getByRole("button", { name: "Dismiss Copied 3 files" }).click();
  await expect(page.getByRole("status")).toHaveText("That notification is gone.");
  await expect(page.getByRole("article")).toHaveCount(3);
  await expect(page.getByRole("region", { name: "Files" }).getByRole("article")).toHaveCount(1);
  // In its place: Mail's group still first, Files after it.
  await expect(page.getByRole("heading", { level: 2 })).toHaveText(["Mail", "Files"]);
});

test("an app that repeats an action key still gets every button", async ({ page }) => {
  const twice: NotificationView = {
    ...MAIL,
    actions: [
      { action: "open", label: "Open" },
      { action: "open", label: "Open again" },
    ],
  };
  await mount(page, "banners", [banners([twice])]);
  await expect(page.getByRole("button", { name: "Open", exact: true })).toHaveCount(1);
  await expect(page.getByRole("button", { name: "Open again" })).toHaveCount(1);
  // Changing the list keeps the buttons right (no stale or lost button).
  await emit(page, banners([{ ...twice, actions: [{ action: "open", label: "Open again" }] }]));
  await expect(page.locator(".note-action")).toHaveText(["Open again"]);
});

test("history closes on Esc and on a click outside", async ({ page }) => {
  await mount(page, "history", [history(HISTORY)]);
  await clearCalls(page);
  await page.keyboard.press("Escape");
  await expect.poll(async () => (await made(page, "surface_close")).length).toBe(1);
  await page.mouse.click(200, 600);
  await expect.poll(async () => (await made(page, "surface_close")).length).toBe(2);
  // A click inside the panel doesn't close it.
  await page.getByRole("dialog", { name: "Notifications" }).getByRole("heading", { name: "Notifications" }).click();
  expect((await made(page, "surface_close")).length).toBe(2);
});

test("golden history", async ({ page }) => {
  await mount(page, "history", [history(HISTORY)]);
  await expect(page.getByRole("article")).toHaveCount(3);
  await page.locator(":focus").evaluate((el) => (el as HTMLElement).blur());
  await expect(page).toHaveScreenshot("history.png");
});

test("axe: history", async ({ page }) => {
  await mount(page, "history", [history(HISTORY)]);
  await expect(page.getByRole("article")).toHaveCount(3);
  expect(await serious(page)).toEqual([]);
  await emit(page, history([]));
  await expect(page.getByText("No notifications")).toBeVisible();
  expect(await serious(page)).toEqual([]);
});

// ---------------------------------------------------------------------- OSD

test("osd shows the level and takes no clicks", async ({ page }) => {
  await mount(page, "osd", [{ event: "osd", data: { kind: "volume", percent: 45 } }]);
  const meter = page.getByRole("meter", { name: "Volume" });
  await expect(meter).toHaveAttribute("aria-valuenow", "45");
  await expect(page.getByText("45%")).toBeVisible();
  const rects = await made(page, "surface_set_input_rects");
  expect(rects).toEqual([{ call: "surface_set_input_rects", args: { rects: [] } }]);
  await emit(page, { event: "osd", data: { kind: "muted", percent: 45 } });
  await expect(page.getByRole("meter", { name: "Muted" })).toHaveAttribute("aria-valuenow", "45");
  await emit(page, { event: "osd", data: { kind: "brightness", percent: 80 } });
  await expect(page.getByRole("meter", { name: "Brightness" })).toHaveAttribute("aria-valuenow", "80");
  await expect(page.getByText("80%")).toBeVisible();
});

test("golden osd-volume", async ({ page }) => {
  await mount(page, "osd", [{ event: "osd", data: { kind: "volume", percent: 45 } }]);
  await expect(page.getByRole("meter", { name: "Volume" })).toBeVisible();
  await expect(page).toHaveScreenshot("osd-volume.png");
});

test("axe: osd", async ({ page }) => {
  await mount(page, "osd", [{ event: "osd", data: { kind: "volume", percent: 45 } }]);
  await expect(page.getByRole("meter", { name: "Volume" })).toBeVisible();
  expect(await serious(page)).toEqual([]);
});
