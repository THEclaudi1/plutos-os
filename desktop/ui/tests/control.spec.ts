import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import type { Call } from "../src/gen/Call";
import type { Event } from "../src/gen/Event";
import type { TierGroup } from "../src/gen/TierGroup";
import { calls, clearCalls, emit, mount } from "./harness";

type ControlData = Extract<Event, { event: "control" }>["data"];

function control(over: Partial<ControlData> = {}): Event {
  return {
    event: "control",
    data: {
      opened: true,
      bluetooth: true,
      focus: false,
      night_light: false,
      brightness: 70,
      volume: 40,
      outputs: [
        { node: 57, name: "Speakers", default: true },
        { node: 61, name: "HDMI", default: false },
      ],
      device_only: false,
      ...over,
    },
  };
}

const WIFI = {
  enabled: true,
  available: true,
  switched_off: false,
  networks: [
    { token: "w1-0", ssid: "Home-5G", strength: 74, secure: true, active: true },
    { token: "w1-1", ssid: "Library", strength: 40, secure: false, active: false },
  ],
};

const TIERS: TierGroup[] = [
  {
    kind: "just_does_it",
    label: "Just does it",
    actions: ["Volume and sound", "Brightness and display", "Wi-Fi"],
  },
  { kind: "asks_first", label: "Asks first", actions: ["Deleting files", "Installing apps"] },
  { kind: "only_you", label: "Only you", actions: ["Passwords", "Payments"] },
];

async function open(page: Page, ev: Event = control()) {
  await mount(page, "control", [ev], {
    replies: { net_wifi_list: { ok: WIFI }, agent_tiers: { ok: TIERS } },
  });
  await expect(page.getByRole("button", { name: /^Wi-Fi/ })).toBeVisible();
}

const slider = (page: Page, name: string) => page.getByRole("slider", { name });
const made = async (page: Page, name: Call["call"]) => (await calls(page)).filter((c) => c.call === name);

test("opening fetches the Wi-Fi list and the tier summary", async ({ page }) => {
  await open(page);
  await expect.poll(async () => (await made(page, "net_wifi_list")).length).toBe(1);
  await expect.poll(async () => (await made(page, "agent_tiers")).length).toBe(1);
  await expect(page.getByRole("button", { name: /^Wi-Fi/ })).toContainText("Home-5G");
  // Each open fetches the pull-only lists again; a plain update does not.
  await emit(page, control({ opened: false, focus: true }));
  await expect(page.getByRole("button", { name: /^Focus/ })).toHaveAttribute("aria-pressed", "true");
  expect((await made(page, "net_wifi_list")).length).toBe(1);
  await emit(page, control({ opened: true }));
  await expect.poll(async () => (await made(page, "net_wifi_list")).length).toBe(2);
  await expect.poll(async () => (await made(page, "agent_tiers")).length).toBe(2);
});

test("sliders move by keyboard arrows in 5% steps", async ({ page }) => {
  await open(page);
  const bright = slider(page, "Brightness");
  await expect(bright).toHaveAttribute("aria-valuenow", "70");
  await bright.focus();
  await clearCalls(page);
  await page.keyboard.press("ArrowRight");
  await expect(bright).toHaveAttribute("aria-valuenow", "75");
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowLeft");
  await expect(bright).toHaveAttribute("aria-valuenow", "65");
  await page.keyboard.press("ArrowUp");
  await expect(bright).toHaveAttribute("aria-valuenow", "70");
  await expect
    .poll(async () => (await made(page, "display_set_brightness")).at(-1))
    .toEqual({ call: "display_set_brightness", args: { percent: 70 } });
  for (const c of await made(page, "display_set_brightness")) {
    expect(c.call === "display_set_brightness" && c.args.percent % 5).toBe(0);
  }

  const sound = slider(page, "Sound");
  await expect(sound).toHaveAttribute("aria-valuenow", "40");
  await expect(sound).toHaveAttribute("aria-valuetext", "40%");
  await sound.focus();
  await page.keyboard.press("ArrowDown");
  await expect(sound).toHaveAttribute("aria-valuenow", "35");
  await expect
    .poll(async () => (await made(page, "sound_set_volume")).at(-1))
    .toEqual({ call: "sound_set_volume", args: { percent: 35 } });
  // A value off the 5% grid snaps to it on the first step.
  await emit(page, control({ opened: false, volume: 42 }));
  await expect(sound).toHaveAttribute("aria-valuenow", "42");
  await page.keyboard.press("ArrowRight");
  await expect(sound).toHaveAttribute("aria-valuenow", "45");
  await page.keyboard.press("End");
  await expect(sound).toHaveAttribute("aria-valuenow", "100");
  await page.keyboard.press("Home");
  await expect(sound).toHaveAttribute("aria-valuenow", "0");
  // The user acting directly: nothing goes to the assistant.
  expect((await calls(page)).filter((c) => c.call.startsWith("agent_"))).toEqual([]);
});

test("no backlight: no brightness slider", async ({ page }) => {
  await open(page, control({ brightness: null }));
  await expect(slider(page, "Sound")).toBeVisible();
  await expect(slider(page, "Brightness")).toHaveCount(0);
});

test("device-only segmented sends agent_set_device_only", async ({ page }) => {
  await open(page);
  const group = page.getByRole("radiogroup", { name: "Where the AI may run" });
  const local = group.getByRole("radio", { name: "This device only" });
  const hybrid = group.getByRole("radio", { name: "Device + cloud" });
  await expect(hybrid).toHaveAttribute("aria-checked", "true");
  await expect(page.getByText("System jobs stay on this device. Slides, documents and new tools are made in the cloud.")).toBeVisible();
  await clearCalls(page);
  await local.click();
  await expect(local).toHaveAttribute("aria-checked", "true");
  await expect(
    page.getByText("Everything stays on this device and works offline. Making slides and tools is slower and simpler."),
  ).toBeVisible();
  expect(await made(page, "agent_set_device_only")).toEqual([{ call: "agent_set_device_only", args: { on: true } }]);
  // Arrows move the choice too, one call each.
  await clearCalls(page);
  await page.keyboard.press("ArrowRight");
  await expect(hybrid).toHaveAttribute("aria-checked", "true");
  await expect(hybrid).toBeFocused();
  expect(await made(page, "agent_set_device_only")).toEqual([{ call: "agent_set_device_only", args: { on: false } }]);
});

test("a device-only choice the host refuses goes back, in words", async ({ page }) => {
  await mount(page, "control", [control()], {
    replies: {
      net_wifi_list: { ok: WIFI },
      agent_tiers: { ok: TIERS },
      agent_set_device_only: { err: "Plutos's assistant isn't running." },
    },
  });
  const local = page.getByRole("radio", { name: "This device only" });
  await local.click();
  await expect(page.getByRole("status")).toHaveText("Plutos's assistant isn't running.");
  await expect(local).toHaveAttribute("aria-checked", "false");
});

test("with the assistant off the choice can't be changed", async ({ page }) => {
  await open(page, control({ device_only: null }));
  const local = page.getByRole("radio", { name: "This device only" });
  await expect(local).toHaveAttribute("aria-disabled", "true");
  await clearCalls(page);
  // Inert, not hidden: a forced click still reaches it and does nothing.
  await local.click({ force: true });
  expect(await made(page, "agent_set_device_only")).toEqual([]);
  await expect(page.getByText("Plutos's assistant isn't running, so this can't be changed now.")).toBeVisible();
});

test("tier summary is read-only", async ({ page }) => {
  await open(page);
  const summary = page.getByRole("region", { name: "What the AI does without asking" });
  await expect(summary).toContainText("Volume and sound, Brightness and display, Wi-Fi");
  await expect(summary).toContainText("Just does it");
  await expect(summary).toContainText("Deleting files, Installing apps");
  await expect(summary).toContainText("Asks first");
  await expect(summary).toContainText("Passwords, Payments");
  await expect(summary).toContainText("Only you");
  // Nothing in it can be pressed, typed into or followed.
  await expect(summary.locator("button, input, select, textarea, a, [role=button], [role=switch], [tabindex]")).toHaveCount(0);
});

test("tiles act directly, never through the assistant", async ({ page }) => {
  await open(page);
  await clearCalls(page);
  const bt = page.getByRole("button", { name: /^Bluetooth/ });
  await expect(bt).toHaveAttribute("aria-pressed", "true");
  await bt.click();
  await expect(bt).toHaveAttribute("aria-pressed", "false");
  await page.getByRole("button", { name: /^Focus/ }).click();
  await page.getByRole("button", { name: /^Night light/ }).click();
  await page.getByRole("button", { name: /^Wi-Fi/ }).click();
  await expect
    .poll(async () => (await calls(page)).filter((c) => c.call !== "net_wifi_list"))
    .toEqual([
      { call: "bt_set_powered", args: { on: false } },
      { call: "focus_set", args: { on: true } },
      { call: "display_night_light", args: { on: true } },
      { call: "net_wifi_set_enabled", args: { on: false } },
    ]);
  // Wi-Fi turned off or on: the list is fetched again.
  await expect.poll(async () => (await made(page, "net_wifi_list")).length).toBe(1);
});

test("a tile the host refuses goes back, in words", async ({ page }) => {
  await mount(page, "control", [control()], {
    replies: {
      net_wifi_list: { ok: WIFI },
      agent_tiers: { ok: TIERS },
      bt_set_powered: { err: "Plutos couldn't turn Bluetooth off." },
    },
  });
  const bt = page.getByRole("button", { name: /^Bluetooth/ });
  await bt.click();
  await expect(page.getByRole("status")).toHaveText("Plutos couldn't turn Bluetooth off.");
  await expect(bt).toHaveAttribute("aria-pressed", "true");
});

test("no Bluetooth adapter: the tile says so and does nothing", async ({ page }) => {
  await open(page, control({ bluetooth: null }));
  const bt = page.getByRole("button", { name: /^Bluetooth/ });
  await expect(bt).toContainText("Not available");
  await expect(bt).toHaveAttribute("aria-disabled", "true");
  await clearCalls(page);
  await bt.click({ force: true });
  expect(await made(page, "bt_set_powered")).toEqual([]);
});

test("no network service: the Wi-Fi tile says so and does nothing", async ({ page }) => {
  await mount(page, "control", [control()], {
    replies: { net_wifi_list: { err: "Plutos can't reach the network service." }, agent_tiers: { ok: TIERS } },
  });
  const wifi = page.getByRole("button", { name: /^Wi-Fi/ });
  await expect(wifi).toContainText("Not available");
  await expect(wifi).toHaveAttribute("aria-disabled", "true");
  await clearCalls(page);
  await wifi.click({ force: true });
  expect(await made(page, "net_wifi_set_enabled")).toEqual([]);
});

test("no Wi-Fi adapter, or a hardware switch: the tile says so", async ({ page }) => {
  const reply = (extra: object) => ({ enabled: false, networks: [], available: true, switched_off: false, ...extra });
  await mount(page, "control", [control()], {
    replies: { net_wifi_list: { ok: reply({ available: false }) }, agent_tiers: { ok: TIERS } },
  });
  const wifi = page.getByRole("button", { name: /^Wi-Fi/ });
  await expect(wifi).toContainText("No Wi-Fi on this computer");
  await expect(wifi).toHaveAttribute("aria-disabled", "true");
  await mount(page, "control", [control()], {
    replies: { net_wifi_list: { ok: reply({ switched_off: true }) }, agent_tiers: { ok: TIERS } },
  });
  await expect(page.getByRole("button", { name: /^Wi-Fi/ })).toContainText("Switched off");
  await page.getByRole("button", { name: "Choose a Wi-Fi network" }).click();
  await expect(page.getByText("Wi-Fi is switched off by a key or switch on this computer.")).toBeVisible();
});

test("sound output choice sends the listed node", async ({ page }) => {
  await open(page);
  const outputs = page.getByRole("radiogroup", { name: "Sound output" });
  await expect(outputs.getByRole("radio", { name: "Speakers" })).toHaveAttribute("aria-checked", "true");
  await clearCalls(page);
  await outputs.getByRole("radio", { name: "HDMI" }).click();
  expect(await made(page, "sound_set_output")).toEqual([{ call: "sound_set_output", args: { node: 61 } }]);
  // One output only: no choice to make.
  await emit(page, control({ opened: false, outputs: [{ node: 57, name: "Speakers", default: true }] }));
  await expect(page.getByRole("radiogroup", { name: "Sound output" })).toHaveCount(0);
});

test("networks join by token; names stay text", async ({ page }) => {
  const hostile = {
    enabled: true,
    available: true,
    switched_off: false,
    networks: [
      { token: "w2-0", ssid: '<img src="http://x/y.png">Cafe', strength: 60, secure: true, active: false },
      ...WIFI.networks,
    ],
  };
  await mount(page, "control", [control()], {
    replies: { net_wifi_list: { ok: hostile }, agent_tiers: { ok: TIERS } },
  });
  await page.getByRole("button", { name: "Choose a Wi-Fi network" }).click();
  const list = page.getByRole("list", { name: "Wi-Fi networks" });
  await expect(list.getByRole("button")).toHaveCount(3);
  await expect(list).toContainText('<img src="http://x/y.png">Cafe');
  expect(await page.locator("img[src^='http']").count()).toBe(0);
  await clearCalls(page);
  await list.getByRole("button", { name: /Library/ }).click();
  expect(await made(page, "net_wifi_connect")).toEqual([{ call: "net_wifi_connect", args: { ap_token: "w1-1" } }]);
  // No page field ever takes a password: the shell's own prompt does.
  expect(await page.locator("input[type=password]").count()).toBe(0);
});

test("Esc closes", async ({ page }) => {
  await open(page);
  await clearCalls(page);
  await page.keyboard.press("Escape");
  expect(await calls(page)).toContainEqual({ call: "surface_close" });
});

test("a click outside the panel closes it; inside does not", async ({ page }) => {
  await open(page);
  await clearCalls(page);
  await page.getByRole("region", { name: "What the AI does without asking" }).click();
  expect(await made(page, "surface_close")).toEqual([]);
  await page.mouse.click(200, 400);
  expect(await made(page, "surface_close")).toEqual([{ call: "surface_close" }]);
});

test("golden control", async ({ page }) => {
  await open(page);
  await expect(page.getByRole("region", { name: "What the AI does without asking" })).toContainText("Only you");
  await expect(page.getByRole("button", { name: /^Wi-Fi/ })).toContainText("Home-5G");
  await page.locator(":focus").evaluate((el) => (el as HTMLElement).blur());
  await expect(page).toHaveScreenshot("control.png");
});

test("axe: no serious or critical violations", async ({ page }) => {
  await open(page);
  const serious = async () => {
    const r = await new AxeBuilder({ page }).analyze();
    return r.violations
      .filter((v) => v.impact === "serious" || v.impact === "critical")
      .map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`);
  };
  await expect(page.getByRole("region", { name: "What the AI does without asking" })).toContainText("Only you");
  expect(await serious()).toEqual([]);
  await page.getByRole("button", { name: "Choose a Wi-Fi network" }).click();
  await expect(page.getByRole("list", { name: "Wi-Fi networks" })).toBeVisible();
  expect(await serious()).toEqual([]);
});
