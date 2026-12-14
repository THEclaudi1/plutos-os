// A file open in Docs or Sheets that something else changes (agent mode design 3.3): the
// window asks which version to keep when it holds unsaved edits, says so when the file is
// gone, keeps quiet when the host says agent mode is off, and never saves over a change it
// was not told about. The host is src/lib/mock-appbridge.ts; the real one is Rust (the
// pikko-office tests reload.rs and reload_sheets.rs).
import { expect, test, type Page } from "@playwright/test";
import { appCalls, mountApp } from "./harness";

const BOOK = { name: "Untitled", saved: false, dirty: false, sheets: [{ name: "Sheet1", rows: 100, cols: 26 }] };

const replies = {
  office_recent: { files: [] },
  docs_new: { name: "Untitled", saved: false },
  sheets_current: { open: false },
  sheets_new: BOOK,
};

async function mount(page: Page, extra: Record<string, unknown>) {
  await mountApp(page, "office", { replies: { ...replies, ...extra } });
  await expect.poll(async () => (await appCalls(page)).some((c) => c.call === "office_dirty")).toBe(true);
}

const count = async (page: Page, call: string) => (await appCalls(page)).filter((c) => c.call === call).length;
const docFrame = (page: Page) => page.frameLocator('iframe[title^="Document"]');
const sheetFrame = (page: Page) => page.frameLocator('iframe[title^="Spreadsheet"]');

test("Docs asks which version to keep when the file changed under unsaved edits", async ({ page }) => {
  await mount(page, { docs_look: { state: "ask" }, docs_keep_mine: { state: "kept" }, docs_take_theirs: { name: "Plan", saved: true } });
  await page.getByRole("button", { name: "New document" }).click();
  const banner = docFrame(page).getByTestId("outside-ask");
  await expect(banner).toBeVisible();
  await expect(banner).toContainText("changed by something else");
  await expect(banner.getByRole("button", { name: "Keep mine" })).toBeVisible();
  await expect(banner.getByRole("button", { name: "Use the other version" })).toBeVisible();
  // The page tells the host whether it holds unsaved edits.
  expect((await appCalls(page)).find((c) => c.call === "docs_look")).toEqual({ call: "docs_look", args: { unsaved: false } });
});

test("Docs: Keep mine and Use the other version each tell the host", async ({ page }) => {
  await mount(page, { docs_look: { state: "ask" }, docs_keep_mine: { state: "kept" }, docs_take_theirs: { name: "Plan", saved: true } });
  await page.getByRole("button", { name: "New document" }).click();
  const banner = docFrame(page).getByTestId("outside-ask");
  await banner.getByRole("button", { name: "Keep mine" }).click();
  await expect.poll(() => count(page, "docs_keep_mine")).toBe(1);
  await expect(docFrame(page).getByText("Kept your version")).toBeVisible();
  // The host still says ask on the next look: the banner returns, and the other choice works.
  await docFrame(page).getByTestId("outside-ask").getByRole("button", { name: "Use the other version" }).click();
  await expect.poll(() => count(page, "docs_take_theirs")).toBe(1);
});

test("Docs says when the file is gone, once, and keeps the text", async ({ page }) => {
  await mount(page, { docs_look: { state: "gone" } });
  await page.getByRole("button", { name: "New document" }).click();
  const banner = docFrame(page).getByTestId("outside-gone");
  await expect(banner).toContainText("isn't there any more");
  await banner.getByRole("button", { name: "OK" }).click();
  await expect(banner).toHaveCount(0);
  // Another look does not bring it back.
  const looks = await count(page, "docs_look");
  await expect.poll(() => count(page, "docs_look"), { timeout: 6000 }).toBeGreaterThan(looks);
  await expect(banner).toHaveCount(0);
});

test("Docs with agent mode off asks the host once and then leaves it alone", async ({ page }) => {
  await mount(page, { docs_look: { state: "off" } });
  await page.getByRole("button", { name: "New document" }).click();
  await expect.poll(() => count(page, "docs_look")).toBe(1);
  await page.waitForTimeout(5000);
  expect(await count(page, "docs_look")).toBe(1);
  await expect(docFrame(page).getByTestId("outside-ask")).toHaveCount(0);
});

test("Docs: a save the host refuses because the file changed shows the choice, not an error", async ({ page }) => {
  await mount(page, {
    docs_look: { state: "same" },
    docs_save_as: { name: "Plan.pikkodoc" },
    docs_save_begin: { upload: 1 },
    docs_save_chunk: null,
    docs_save_end: { err: "changed_outside: This file was changed by something else after you opened it, so I haven't saved over it." },
  });
  await page.getByRole("button", { name: "New document" }).click();
  await docFrame(page).getByRole("button", { name: "Save" }).first().click();
  await expect(docFrame(page).getByTestId("outside-ask")).toBeVisible();
  await expect(docFrame(page).getByText("changed_outside")).toHaveCount(0);
});

test("Sheets asks which version to keep and the buttons tell the host", async ({ page }) => {
  await mount(page, { sheets_look: { state: "ask" }, sheets_keep_mine: { state: "kept" }, sheets_take_theirs: { ...BOOK, name: "Theirs", saved: true } });
  await page.getByRole("button", { name: "New spreadsheet" }).click();
  const banner = sheetFrame(page).getByTestId("outside-ask");
  await expect(banner).toBeVisible();
  await banner.getByRole("button", { name: "Keep mine" }).click();
  await expect.poll(() => count(page, "sheets_keep_mine")).toBe(1);
  await sheetFrame(page).getByTestId("outside-ask").getByRole("button", { name: "Use the other version" }).click();
  await expect.poll(() => count(page, "sheets_take_theirs")).toBe(1);
});

test("Sheets with agent mode off asks the host once", async ({ page }) => {
  await mount(page, { sheets_look: { state: "off" } });
  await page.getByRole("button", { name: "New spreadsheet" }).click();
  await expect.poll(() => count(page, "sheets_look")).toBe(1);
  await page.waitForTimeout(5000);
  expect(await count(page, "sheets_look")).toBe(1);
});
