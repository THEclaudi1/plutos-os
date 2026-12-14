// Settings, AI & privacy: the "Control from your phone" card, with
// src/lib/mock-appbridge.ts in place of the app host (the real backend is
// Rust: pikko-settings' phone module over the link service's control socket,
// tested there and in the phone-control rig). The page works nothing out:
// every state comes from the host, and every change is one call.
import { expect, test, type Page } from "@playwright/test";
import type { PhoneInfoReply } from "../src/gen/apps/PhoneInfoReply";
import type { PhoneQrReply } from "../src/gen/apps/PhoneQrReply";
import { appCalls, mountApp, setReply } from "./harness";
import { qrPath } from "../src/apps/settings/pages/phoneQr";

const AI = {
  ai_overview: {
    status: { device_only: false, cloud_configured: false, local_model: false, safe_mode: null },
    prefs: {
      cloud_model: "model",
      tone: "brief",
      formality: "friendly",
      assistant_name: "Plutos",
      window_sort: false,
      show_me_how: false,
      notes_cloud: "ask",
      cloud_folders: [],
    },
    spend: { month_cents: 0, cap_usd: 10 },
    tiers: [],
  },
  ai_privacy_dashboard: { cloud_log: [], camera_in_use: [], mic_in_use: [] },
  ai_never_show_list: { defaults: [], mine: [], installed: [] },
  prefs_get: false,
};

const OFF: PhoneInfoReply = { available: true, on: false, running: false, phones: [], pairing: { state: "idle" } };
const PIXEL = { id: "ab12", name: "Pixel 8", level: "view_and_approve" as const, paired_unix: 1_790_000_000, connected: true };
const ON: PhoneInfoReply = { ...OFF, on: true, running: true, phones: [PIXEL] };

/** A square of dark and light that looks like a code; the real rows come from Rust. */
const ROWS = Array.from({ length: 29 }, (_, y) =>
  Array.from({ length: 29 }, (_, x) => {
    const finder = (x < 8 && y < 8) || (x > 20 && y < 8) || (x < 8 && y > 20);
    if (finder) return (x % 7 === 0 || y % 7 === 0 || (x % 7 > 1 && x % 7 < 5 && y % 7 > 1 && y % 7 < 5)) ? "1" : "0";
    return (x * 7 + y * 13 + x * y) % 3 === 0 ? "1" : "0";
  }).join(""),
);
const QR: PhoneQrReply = { rows: ROWS, link: "https://phone.example.test/#v=1", expires_in: 300 };

const card = (page: Page) => page.locator("section.phone");
const calls = async (page: Page, name: string) => (await appCalls(page)).filter((c) => c.call === name);

async function open(page: Page, info: PhoneInfoReply, more: Record<string, unknown> = {}) {
  await mountApp(page, "settings", { page: "ai", replies: { ...AI, phone_info: info, ...more } });
  await expect(card(page)).toBeVisible();
  await card(page).scrollIntoViewIfNeeded();
}

test("with no relay set up the card says so and offers nothing", async ({ page }) => {
  await open(page, { ...OFF, available: false });
  await expect(card(page).getByText("Phone control isn't available yet.")).toBeVisible();
  await expect(card(page).getByRole("switch")).toBeDisabled();
  await expect(card(page).getByRole("button")).toHaveCount(0);
  expect((await appCalls(page)).filter((c) => c.call.startsWith("phone_") && c.call !== "phone_info")).toEqual([]);
  await expect(card(page)).toHaveScreenshot("settings-phone-unavailable.png");
});

test("the switch turns phone control on, and says it is starting until the service answers", async ({ page }) => {
  await open(page, OFF);
  await expect(card(page).getByRole("switch")).not.toBeChecked();
  await expect(card(page).getByRole("button", { name: /Show code/ })).toHaveCount(0);
  await setReply(page, "phone_set_on", { ...OFF, on: true, running: false });
  await setReply(page, "phone_info", { ...OFF, on: true, running: false });
  await card(page).getByRole("switch").click();
  await expect(card(page).getByRole("status")).toHaveText("Starting…");
  expect(await calls(page, "phone_set_on")).toEqual([{ call: "phone_set_on", args: { on: true } }]);
  // The service is up: the pairing button appears.
  await setReply(page, "phone_info", { ...OFF, on: true, running: true });
  await expect(card(page).getByRole("button", { name: "Show code…" })).toBeVisible();
});

test("the host's refusal is shown in its own words", async ({ page }) => {
  await open(page, OFF, { phone_set_on: { err: "I couldn't save that choice." } });
  await card(page).getByRole("switch").click();
  await expect(card(page).getByRole("alert")).toHaveText("I couldn't save that choice.");
});

test("paired phones are listed by name, level and connection, and one can be removed", async ({ page }) => {
  const other = { id: "cd34", name: "Aman's <b>phone</b>", level: "view_only" as const, paired_unix: 1_790_100_000, connected: false };
  await open(page, { ...ON, phones: [PIXEL, other] });
  const list = card(page).getByRole("list", { name: "Paired phones" });
  await expect(list.getByRole("listitem")).toHaveCount(2);
  await expect(list).toContainText("Pixel 8");
  await expect(list).toContainText("View and approve · Connected now");
  // The name is text, never markup.
  await expect(list).toContainText("Aman's <b>phone</b>");
  await expect(list.locator("b")).toHaveCount(0);
  await expect(list.getByRole("listitem").nth(1)).toContainText("View only");
  await expect(card(page).getByRole("button", { name: "Pair another phone" })).toHaveCount(0);
  await expect(card(page).getByText("Pair another phone")).toBeVisible();
  await expect(card(page)).toHaveScreenshot("settings-phone-list.png");

  await setReply(page, "phone_remove", { ...ON, phones: [PIXEL] });
  await setReply(page, "phone_info", { ...ON, phones: [PIXEL] });
  await list.getByRole("button", { name: "Remove Aman's <b>phone</b>" }).click();
  await expect(list.getByRole("listitem")).toHaveCount(1);
  expect(await calls(page, "phone_remove")).toEqual([{ call: "phone_remove", args: { id: "cd34" } }]);
});

test("with no phones the card offers to pair one", async ({ page }) => {
  await open(page, { ...ON, phones: [] });
  await expect(card(page).getByText("No phones are paired.")).toBeVisible();
  await expect(card(page).getByText("Pair a phone", { exact: true })).toBeVisible();
  await expect(card(page).getByRole("button", { name: "Remove all phones" })).toHaveCount(0);
});

test("pairing shows the QR for five minutes and can be cancelled", async ({ page }) => {
  await open(page, ON, { phone_pair_start: QR });
  await setReply(page, "phone_info", { ...ON, pairing: { state: "waiting", expires_in: 300 } });
  await card(page).getByRole("button", { name: "Show code…" }).click();
  const qr = card(page).getByRole("img", { name: "QR code to scan with your phone" });
  await expect(qr).toBeVisible();
  await expect(card(page)).toContainText("It's good for 5 minutes and works once.");
  await expect(card(page).getByRole("timer")).toContainText("left");
  // The link and its secret are in the QR, not printed on the page.
  await expect(card(page)).not.toContainText("phone.example.test");
  await expect(card(page)).toHaveScreenshot("settings-phone-qr.png");
  expect(await calls(page, "phone_pair_start")).toHaveLength(1);

  await setReply(page, "phone_pair_cancel", ON);
  await setReply(page, "phone_info", ON);
  await card(page).getByRole("button", { name: "Cancel" }).click();
  await expect(qr).toHaveCount(0);
  expect(await calls(page, "phone_pair_cancel")).toHaveLength(1);
});

test("the QR goes by itself when the pairing ends", async ({ page }) => {
  await open(page, ON, { phone_pair_start: QR });
  await setReply(page, "phone_info", { ...ON, pairing: { state: "waiting", expires_in: 300 } });
  await card(page).getByRole("button", { name: "Show code…" }).click();
  await expect(card(page).getByRole("img", { name: /QR code/ })).toBeVisible();
  await setReply(page, "phone_info", ON);
  await expect(card(page).getByRole("img", { name: /QR code/ })).toHaveCount(0);
  await expect(card(page).getByRole("button", { name: "Show code…" })).toBeVisible();
});

const ASKING: PhoneInfoReply = { ...ON, pairing: { state: "request", name: "Pixel 8", code: "4821", expires_in: 118 } };

test("the Allow prompt names the phone and shows the code to compare", async ({ page }) => {
  await open(page, ASKING);
  const dlg = card(page).getByRole("alertdialog");
  await expect(dlg).toContainText("Pixel 8 wants to control this computer.");
  await expect(dlg).toContainText("Check this code: 4821");
  await expect(dlg).toContainText("view and approve");
  await expect(dlg).toContainText("Forgotten in 1:5");
  await expect(card(page).getByRole("img", { name: /QR code/ })).toHaveCount(0);
  await expect(card(page)).toHaveScreenshot("settings-phone-allow.png");
});

test("Allow answers for the code on screen, Deny forgets the phone", async ({ page }) => {
  await open(page, ASKING, { phone_allow: ON, phone_deny: ON });
  await setReply(page, "phone_info", ON);
  await card(page).getByRole("button", { name: "Allow" }).click();
  expect(await calls(page, "phone_allow")).toEqual([{ call: "phone_allow", args: { code: "4821" } }]);
  await expect(card(page).getByRole("alertdialog")).toHaveCount(0);

  await setReply(page, "phone_info", ASKING);
  await expect(card(page).getByRole("alertdialog")).toBeVisible();
  await setReply(page, "phone_info", ON);
  await card(page).getByRole("button", { name: "Deny" }).click();
  expect(await calls(page, "phone_deny")).toHaveLength(1);
});

test("a phone's name can't break out of the Allow prompt", async ({ page }) => {
  await open(page, { ...ASKING, pairing: { state: "request", name: "<img src=x onerror=alert(1)> Pixel", code: "0042", expires_in: 100 } });
  await expect(card(page).getByRole("alertdialog")).toContainText("<img src=x onerror=alert(1)> Pixel wants to control this computer.");
  await expect(card(page).locator("img")).toHaveCount(0);
});

test("Remove all phones asks once more, and Keep them changes nothing", async ({ page }) => {
  await open(page, ON, { phone_remove_all: { ...ON, phones: [] } });
  await card(page).getByRole("button", { name: "Remove all phones" }).click();
  await expect(card(page)).toContainText("Remove every phone and start over with a new key?");
  await card(page).getByRole("button", { name: "Keep them" }).click();
  expect(await calls(page, "phone_remove_all")).toHaveLength(0);
  await card(page).getByRole("button", { name: "Remove all phones" }).click();
  await setReply(page, "phone_info", { ...ON, phones: [] });
  await card(page).getByRole("button", { name: "Remove all" }).click();
  await expect(card(page).getByText("No phones are paired.")).toBeVisible();
  expect(await calls(page, "phone_remove_all")).toHaveLength(1);
});

test("the card never asks for more than its own calls", async ({ page }) => {
  await open(page, ON);
  const names = new Set((await appCalls(page)).map((c) => c.call).filter((n) => n.startsWith("phone_")));
  expect([...names]).toEqual(["phone_info"]);
});

test("qrPath draws runs of dark squares inside the quiet zone", () => {
  expect(qrPath(["110", "001"])).toBe("M4 4h2v1h-2zM6 5h1v1h-1z");
  expect(qrPath(["000"])).toBe("");
});
