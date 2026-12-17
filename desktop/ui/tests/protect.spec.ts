import { expect, test, type Page } from "@playwright/test";
import type { Rect } from "../src/gen/Rect";
import { clearCalls, mount, rawCalls } from "./harness";

type Sent = Rect[];

/** The protected-rects reports the page made, in order. */
async function reports(page: Page): Promise<Sent[]> {
  const all = await rawCalls(page);
  return all.flatMap((c) => (c.call === "surface_set_protected_rects" ? [c.args.rects] : []));
}

/** The last report, once one has been made. */
async function lastReport(page: Page): Promise<Sent> {
  await expect.poll(async () => (await reports(page)).length).toBeGreaterThan(0);
  const all = await reports(page);
  return all[all.length - 1]!;
}

/** Adds a box to the page at a fixed place; `protect` marks it. */
function addBox(page: Page, id: string, box: { x: number; y: number; w: number; h: number }, protect: boolean) {
  return page.evaluate(
    ([i, b, p]) => {
      const el = document.createElement("div");
      el.id = i as string;
      if (p) el.setAttribute("data-pikko-protected", "");
      const r = b as { x: number; y: number; w: number; h: number };
      Object.assign(el.style, {
        position: "fixed",
        left: `${r.x}px`,
        top: `${r.y}px`,
        width: `${r.w}px`,
        height: `${r.h}px`,
      });
      document.body.append(el);
    },
    [id, box, protect] as const,
  );
}

// Any surface does: the OSD draws nothing protected of its own.
const SURFACE = "osd";

test("reports_an_empty_list_when_none_remain", async ({ page }) => {
  await mount(page, SURFACE);
  // A surface with nothing protected still says so (the host would
  // otherwise cover its whole input region after 250 ms).
  expect(await lastReport(page)).toEqual([]);
  await addBox(page, "a", { x: 10, y: 20, w: 100, h: 50 }, true);
  await expect.poll(async () => (await lastReport(page)).length).toBe(1);
  await page.evaluate(() => document.getElementById("a")!.remove());
  await expect.poll(async () => (await lastReport(page)).length).toBe(0);
  const all = await reports(page);
  expect(all.length).toBeGreaterThanOrEqual(3);
});

test("reports_each_marked_element_on_resize_and_removal", async ({ page }) => {
  await mount(page, SURFACE);
  await addBox(page, "a", { x: 10, y: 20, w: 100, h: 50 }, true);
  await addBox(page, "b", { x: 300, y: 400, w: 200, h: 80 }, true);
  await expect
    .poll(() => lastReport(page))
    .toEqual([
      { x: 10, y: 20, width: 100, height: 50 },
      { x: 300, y: 400, width: 200, height: 80 },
    ]);
  // Resize one: a new report with the new size.
  await page.evaluate(() => {
    document.getElementById("b")!.style.width = "260px";
  });
  await expect
    .poll(() => lastReport(page))
    .toEqual([
      { x: 10, y: 20, width: 100, height: 50 },
      { x: 300, y: 400, width: 260, height: 80 },
    ]);
  // Remove the first: only the second remains.
  await page.evaluate(() => document.getElementById("a")!.remove());
  await expect.poll(() => lastReport(page)).toEqual([{ x: 300, y: 400, width: 260, height: 80 }]);
  // A fractional edge is covered, not cut.
  await page.evaluate(() => {
    const b = document.getElementById("b")!;
    b.style.left = "300.4px";
    b.style.width = "100.3px";
  });
  await expect.poll(() => lastReport(page)).toEqual([{ x: 300, y: 400, width: 101, height: 80 }]);
});

test("unmarked_elements_are_not_reported", async ({ page }) => {
  await mount(page, SURFACE);
  await addBox(page, "plain", { x: 5, y: 5, w: 300, h: 300 }, false);
  await addBox(page, "marked", { x: 50, y: 60, w: 70, h: 80 }, true);
  await expect.poll(() => lastReport(page)).toEqual([{ x: 50, y: 60, width: 70, height: 80 }]);
  // A marked element with nothing to show (no size) is not sent either.
  await addBox(page, "empty", { x: 9, y: 9, w: 0, h: 0 }, true);
  await page.evaluate(() => {
    document.getElementById("marked")!.style.display = "none";
  });
  await expect.poll(() => lastReport(page)).toEqual([]);
});

test("reports_once_per_frame_for_a_burst_of_changes", async ({ page }) => {
  await mount(page, SURFACE);
  await expect.poll(async () => (await reports(page)).length).toBeGreaterThan(0);
  await clearCalls(page);
  // Twenty changes in one task, then let frames pass.
  await page.evaluate(() => {
    for (let i = 0; i < 20; i++) {
      const el = document.createElement("div");
      el.setAttribute("data-pikko-protected", "");
      Object.assign(el.style, {
        position: "fixed",
        left: `${i * 10}px`,
        top: "100px",
        width: "8px",
        height: "8px",
      });
      document.body.append(el);
    }
  });
  await expect.poll(async () => (await reports(page)).length).toBeGreaterThan(0);
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => done(null)))));
  const burst = await reports(page);
  expect(burst).toHaveLength(1);
  expect(burst[0]).toHaveLength(20);
});
