// The Plutos logo and its motion (src/lib/components/Logo.tsx, logo.css): it
// builds itself once in 1.5 s where it plays (greeter, first run, About),
// rests everywhere else, the moon orbits while the assistant works
// ("thinking"), and with reduced motion it is the finished logo, still.
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import type { Event } from "../src/gen/Event";
import { emit, mount } from "./harness";

const TOKENS = readFileSync(join(resolve(import.meta.dirname, ".."), "src/lib/tokens.css"), "utf8");
const tokenMs = (name: string) => Number.parseFloat(new RegExp(`--${name}:\\s*([^;]+);`).exec(TOKENS)![1]!);

const A11Y = (reduce: boolean): Event => ({
  event: "a11y",
  data: { high_contrast: false, reduce_motion: reduce, text_scale: 1 },
});

const open = async (page: Page, reduce = false) => {
  await mount(page, "greeter", [A11Y(reduce)], { motion: true });
  await expect(page.locator(".brand .logo").first()).toBeVisible();
};

const anim = (page: Page, selector: string) =>
  page.locator(selector).first().evaluate((el) => {
    const s = getComputedStyle(el);
    return { name: s.animationName, duration: s.animationDuration, count: s.animationIterationCount, transform: s.transform };
  });

test("the greeter's logo builds itself once, in the token's 1.5 s, and holds", async ({ page }) => {
  await open(page);
  const stem = await anim(page, ".brand .logo .st");
  expect(stem.name).toBe("logo-stem");
  expect(stem.count).toBe("1");
  expect(stem.duration).toBe(`${tokenMs("dur-logo-build") / 1000}s`);
  expect(tokenMs("dur-logo-build")).toBeLessThanOrEqual(1600);
  // Every piece has finished within three seconds and rests at full size.
  await page.waitForFunction(() => document.getAnimations().every((a) => a.playState === "finished"), undefined, { timeout: 3000 });
  expect(await anim(page, ".brand .logo .st")).toMatchObject({ transform: "matrix(1, 0, 0, 1, 0, 0)" });
  expect(await anim(page, ".brand .logo .bw")).toMatchObject({ transform: "matrix(1, 0, 0, 1, 0, 0)" });
  // The wordmark is six letters, all in.
  const letters = page.locator(".brand .logo-word span");
  await expect(letters).toHaveText(["p", "l", "u", "t", "o", "s"]);
  for (const l of await letters.all()) await expect(l).toHaveCSS("opacity", "1");
});

test("the logo only moves with motion on, and only with opacity, scale, rotate and translate", async ({ page }) => {
  await open(page);
  const props = await page.evaluate(() =>
    document
      .getAnimations()
      .filter((a) => (a as CSSAnimation).animationName.startsWith("logo-"))
      .flatMap((a) => (a.effect as KeyframeEffect).getKeyframes().flatMap((k) => Object.keys(k)))
      .filter((k) => !["offset", "easing", "composite", "computedOffset"].includes(k)),
  );
  expect(props.length).toBeGreaterThan(0);
  expect(new Set(props)).toEqual(new Set(["transform", "opacity", "translate"]));
});

test("with reduced motion the logo shows its finished frame and nothing plays", async ({ page }) => {
  await open(page, true);
  for (const part of [".st", ".bw", ".ht", ".ob", ".mn"]) {
    const a = await anim(page, `.brand .logo ${part}`);
    expect(a.name, part).toBe("none");
  }
  expect(await anim(page, ".brand .logo .st")).toMatchObject({ transform: "none" });
  expect(await anim(page, ".brand .logo-word span")).toMatchObject({ name: "none" });
  await expect(page.locator(".brand .logo-word span").first()).toHaveCSS("opacity", "1");
});

test("thinking: the moon orbits and the heart beats, forever; reduced motion stills them", async ({ page }) => {
  await open(page);
  await page.evaluate(() => document.querySelector(".brand .logo")!.setAttribute("class", "logo think"));
  const orbit = await anim(page, ".brand .logo .ob");
  expect(orbit.name).toBe("logo-spin");
  expect(orbit.count).toBe("infinite");
  expect(orbit.duration).toBe(`${tokenMs("dur-logo-orbit") / 1000}s`);
  expect((await anim(page, ".brand .logo .ht")).name).toBe("logo-beat");
  await emit(page, A11Y(true));
  await page.evaluate(() => document.querySelector(".brand .logo")!.setAttribute("class", "logo think"));
  expect((await anim(page, ".brand .logo .ob")).name).toBe("none");
  expect((await anim(page, ".brand .logo .ht")).name).toBe("none");
});

test("the logo is named once, and the lock screen's rests", async ({ page }) => {
  await open(page);
  await expect(page.getByRole("img", { name: "Plutos" })).toHaveCount(1);
  await page.goto("about:blank");
  await mount(page, "lock", [{ event: "lock_view", data: { time: "10:42", date: "Friday 27 November", cards: [], held: null } }], { motion: true });
  await expect(page.locator(".brand .logo-lockup")).toBeVisible();
  expect(await anim(page, ".brand .logo .st")).toMatchObject({ name: "none" });
});
