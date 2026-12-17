// The conversation home (surface `home`): the rail of jobs, the thread, the
// composer and each card. Goldens are of the real page at 1440x900.
import { readFileSync } from "node:fs";
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import type { Event } from "../src/gen/Event";
import type { HomeClockRow } from "../src/gen/HomeClockRow";
import type { HomeJob } from "../src/gen/HomeJob";
import { draftFrom } from "../src/surfaces/home/model";
import { calls, clearCalls, emit, mount } from "./harness";

const AP = "6f1c2b9e-3d4a-4f5b-8c7d-9e0f1a2b3c4d";
const J1 = "11111111-1111-4111-8111-111111111111";
const J2 = "22222222-2222-4222-8222-222222222222";
const J3 = "33333333-3333-4333-8333-333333333333";
const RUN = "44444444-4444-4444-8444-444444444444";

const ASSISTANT: Event = {
  event: "home_assistant",
  data: { mode: "cloud", name: "Plutos", provider: "Aster", person: "Asha", cloud_configured: true, online: true },
};

const job = (id: string, name: string, over: Partial<HomeJob> = {}): HomeJob => ({
  id,
  name,
  what: name,
  schedule: { kind: "daily", at: "08:00" },
  looks_at: ["files"],
  does: "",
  asks_first: [],
  never: [],
  builtin: null,
  state: "idle",
  step: null,
  of: null,
  status: "",
  last_run_unix: null,
  next_run_unix: null,
  ...over,
});

const JOBS: HomeJob[] = [
  job(J1, "Assignment watch", { state: "running", step: 2, of: 5, status: "Checking the portal" }),
  job(J2, "Downloads tidy-up", { state: "waiting", status: "Needs your OK" }),
  job(J3, "Morning brief", { builtin: "brief", status: "Ran at 8:00", schedule: { kind: "daily", at: "08:00" } }),
];

const THREAD = {
  v: 1,
  items: [
    { id: "a1", at: 1, kind: "assistant", text: "Good morning. I looked through your week." },
    {
      id: "b1",
      at: 2,
      kind: "brief",
      made: "8:00 AM",
      lines: ["2 jobs are working for you.", "1 question is waiting for your OK.", "No calendar is connected yet."],
    },
    { id: "m1", at: 3, kind: "me", text: "Find my physics revision plan" },
    {
      id: "f1",
      at: 4,
      kind: "file",
      token: "f1",
      name: "Physics revision plan.xlsx",
      folder: "Documents › Physics",
      size_kb: 20,
      modified_unix: 1800000000,
    },
    {
      id: "ap-" + AP,
      at: 5,
      kind: "approval",
      approval: AP,
      summary: "Delete 14 old installers from Downloads?",
      details: ["setup-1.exe", "setup-2.exe"],
      not_run: [],
      approve_label: "Delete them",
      place: "device",
      job: "Downloads tidy-up",
      open: true,
    },
    { id: "run-" + RUN, at: 6, kind: "progress", job: J1, run: RUN, name: "Assignment watch", step: 2, of: 5, lines: ["Checking the portal"], open: true },
  ],
};

/** Saturday 12 December, 8:04, so the greeting and the date are the same on every run. */
test.beforeEach(async ({ page }) => {
  await page.clock.setFixedTime(new Date(2026, 11, 12, 8, 4));
});

const seeded = (thread: unknown = THREAD) => ({ home_thread_load: { ok: { json: JSON.stringify(thread), damaged: false } } });

async function saved(page: Page) {
  await page.waitForTimeout(700);
  const c = (await calls(page)).filter((x) => x.call === "home_thread_save");
  const last = c.at(-1);
  return last && last.call === "home_thread_save" ? (JSON.parse(last.args.json) as typeof THREAD) : null;
}

test("an empty home greets, offers things to try, and shows an empty rail", async ({ page }) => {
  await mount(page, "home", [ASSISTANT, { event: "home_jobs", data: { jobs: [] } }]);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Good morning, Asha");
  await expect(page.locator(".hello p")).toContainText(/Saturday.*12|12.*Saturday/);
  await expect(page.getByPlaceholder("Ask Plutos, give it a job, or drop a file")).toBeVisible();
  await expect(page.getByText("Nothing running")).toBeVisible();
  await expect(page.getByText("Your assistant: Aster")).toBeVisible();
  await expect(page.locator(".first .chip")).toHaveText(["Find my electricity bill", "Every Sunday evening, check my bills", "Free up space"]);
  await expect(page.getByRole("button", { name: "Voice isn't ready yet" })).toHaveAttribute("aria-disabled", "true");
  await expect(page).toHaveScreenshot("home-empty.png");
});

test("each thing to try does what it says: an ask, a job to look over, an ask", async ({ page }) => {
  for (const text of ["Find my electricity bill", "Free up space"]) {
    await mount(page, "home", [ASSISTANT, { event: "home_jobs", data: { jobs: [] } }]);
    await page.getByRole("button", { name: text, exact: true }).click();
    await expect.poll(async () => (await calls(page)).filter((c) => c.call === "home_ask")).toEqual([{ call: "home_ask", args: { text } }]);
  }
  await mount(page, "home", [ASSISTANT, { event: "home_jobs", data: { jobs: [] } }]);
  await page.getByRole("button", { name: "Every Sunday evening, check my bills", exact: true }).click();
  await expect(page.getByLabel(/New job/)).toContainText("Sundays at 18:00");
  await page.getByRole("button", { name: "Start job" }).click();
  expect((await calls(page)).find((c) => c.call === "home_job_create")).toMatchObject({
    args: { job: { what: "Every Sunday evening, check my bills.", schedule: { kind: "weekly", day: "sun", at: "18:00" } } },
  });
  expect((await calls(page)).some((c) => c.call === "home_ask")).toBe(false);
});

test("a saved thread comes back with every card type", async ({ page }) => {
  await mount(page, "home", [ASSISTANT, { event: "home_jobs", data: { jobs: JOBS } }, { event: "jobs_running", data: { running: 1, waiting: 1 } }], {
    replies: seeded(),
  });
  // The host offers the waiting question again, so it stays open.
  await emit(page, {
    event: "agent_card_pushed",
    data: {
      kind: "needs_approval",
      id: AP,
      summary: "Delete 14 old installers from Downloads?",
      details: ["setup-1.exe", "setup-2.exe"],
      not_run: [],
      approve_label: "Delete them",
      place: "device",
    },
  });
  await expect(page.getByText("Physics revision plan.xlsx")).toBeVisible();
  await expect(page.getByText("Here's your day")).toBeVisible();
  await expect(page.getByText("Your brief, made at 8:00 AM.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Delete them" })).toBeVisible();
  await expect(page.getByText("2 jobs running", { exact: false })).toBeVisible();
  await expect(page).toHaveScreenshot("home-thread.png");
});

test("the rail shows each job's state, a running job's progress, and a dashed draft", async ({ page }) => {
  await mount(page, "home", [ASSISTANT, { event: "home_jobs", data: { jobs: JOBS } }, { event: "jobs_running", data: { running: 1, waiting: 1 } }]);
  const rail = page.getByLabel("Working for you");
  await expect(rail.locator(".job.running")).toContainText("Step 2 of 5");
  await expect(rail.locator(".job.waiting")).toContainText("Needs your OK");
  await expect(rail.locator("progress")).toHaveCount(1);
  await page.getByPlaceholder(/Ask Plutos/).fill("Every Sunday evening, check my assignments");
  await page.keyboard.press("Enter");
  await expect(rail.locator(".job.draft")).toContainText("Waiting for you to start it");
  await expect(rail).toHaveScreenshot("home-rail.png");
});

test("a job's buttons act on that job", async ({ page }) => {
  await mount(page, "home", [ASSISTANT, { event: "home_jobs", data: { jobs: JOBS } }]);
  await page.getByRole("button", { name: /Morning brief/ }).click();
  await expect(page.getByRole("button", { name: "Delete" })).toHaveCount(0); // the brief is turned off, not deleted
  await page.getByRole("button", { name: "Turn off" }).click();
  await page.getByRole("button", { name: /Assignment watch/ }).click();
  await page.getByRole("button", { name: "Run now" }).click();
  const c = await calls(page);
  expect(c).toContainEqual({ call: "home_job_act", args: { id: J3, act: "pause" } });
  expect(c).toContainEqual({ call: "home_job_act", args: { id: J1, act: "run_now" } });
});

test("an ask goes to the assistant and files come back as cards that open", async ({ page }) => {
  await mount(page, "home", [ASSISTANT, { event: "home_jobs", data: { jobs: [] } }]);
  await page.getByPlaceholder(/Ask Plutos/).fill("find my physics notes");
  await page.keyboard.press("Enter");
  await emit(page, { event: "agent_card", data: { kind: "working", place: "device" } });
  await expect(page.getByText("Working on this computer…")).toBeVisible();
  await emit(page, {
    event: "home_files",
    data: {
      message: "I found one.",
      files: [{ token: "f7", name: "Physics notes.docx", folder: "Documents › Physics", size_kb: 80, modified_unix: null }],
      place: "device",
    },
  });
  await expect(page.getByText("Working on this computer…")).toHaveCount(0);
  await expect(page.getByText("Physics notes.docx")).toBeVisible();
  await clearCalls(page);
  await page.getByRole("button", { name: "Open", exact: true }).click();
  await expect.poll(async () => (await calls(page)).map((c) => c.call)).toContain("home_side_panel");
  expect(await calls(page)).toEqual([
    { call: "home_open_file", args: { token: "f7", with: "default" } },
    { call: "home_side_panel", args: { on: true } },
  ]);
});

test("the first call is home_ask with the text", async ({ page }) => {
  await mount(page, "home", [ASSISTANT]);
  await page.getByPlaceholder(/Ask Plutos/).fill("free up space");
  await page.keyboard.press("Enter");
  expect((await calls(page)).find((c) => c.call === "home_ask")).toEqual({ call: "home_ask", args: { text: "free up space" } });
  await expect(page.getByText("free up space", { exact: true })).toBeVisible();
});

test("an approval is answered once and is protected from computer control", async ({ page }) => {
  await mount(page, "home", [
    ASSISTANT,
    {
      event: "agent_card_pushed",
      data: {
        kind: "needs_approval",
        id: AP,
        summary: "Delete 14 old installers from Downloads?",
        details: ["setup-1.exe"],
        not_run: [],
        approve_label: "Delete them",
        place: "device",
      },
    },
  ], { replies: { agent_approve: { ok: { kind: "done", message: "Done. 14 installers are in the Bin.", place: "device", change_id: null }, delayMs: 100 } } });
  const card = page.getByLabel(/Needs your OK/);
  await expect(card).toHaveAttribute("data-pikko-protected", "");
  await expect(card).toHaveScreenshot("home-approval.png");
  await page.getByRole("button", { name: "See the list" }).click();
  await expect(page.getByRole("list", { name: "What changes" })).toContainText("setup-1.exe");
  const approve = page.getByRole("button", { name: "Delete them" });
  await approve.dblclick();
  await expect(page.getByText("Done. 14 installers are in the Bin.")).toBeVisible();
  await expect(page.getByText("Approved.")).toBeVisible();
  expect((await calls(page)).filter((c) => c.call === "agent_approve")).toEqual([{ call: "agent_approve", args: { id: AP } }]);
  await expect(card).not.toHaveAttribute("data-pikko-protected", "");
});

test("Not now declines once and leaves a plain line", async ({ page }) => {
  await mount(page, "home", [
    ASSISTANT,
    { event: "agent_card_pushed", data: { kind: "needs_approval", id: AP, summary: "Empty the Bin?", details: [], not_run: [], approve_label: "Empty it", place: null } },
  ]);
  await page.getByRole("button", { name: "Not now" }).click();
  await expect(page.getByText("Not now. Nothing was changed.")).toBeVisible();
  expect((await calls(page)).filter((c) => c.call === "agent_decline")).toHaveLength(1);
});

test("a question from before a restart expires unless agentd offers it again", async ({ page }) => {
  await mount(page, "home", [ASSISTANT], { replies: seeded() });
  await expect(page.getByText("Expired when Plutos restarted", { exact: false })).toBeVisible({ timeout: 6000 });
  await expect(page.getByRole("button", { name: "Delete them" })).toHaveCount(0);
});

test("a job card is drafted from what is typed and starts the job", async ({ page }) => {
  await mount(page, "home", [ASSISTANT, { event: "home_jobs", data: { jobs: [] } }]);
  await page.getByPlaceholder(/Ask Plutos/).fill("Every Sunday evening, check my assignments");
  await page.keyboard.press("Enter");
  const card = page.getByLabel(/New job/);
  await expect(card).toContainText("Sundays at 18:00");
  await expect(card).toContainText("Asks you first");
  await expect(card).toContainText("Never");
  expect((await calls(page)).some((c) => c.call === "home_ask")).toBe(false);
  await expect(card).toHaveScreenshot("home-jobcard.png");
  await page.getByRole("button", { name: "Start job" }).click();
  const create = (await calls(page)).find((c) => c.call === "home_job_create");
  expect(create).toMatchObject({ args: { job: { schedule: { kind: "weekly", day: "sun", at: "18:00" }, looks_at: ["files", "documents"] } } });
  await expect(page.getByText(/Started\./).first()).toBeVisible();
});

test("Try it once now makes a manual job and runs it when it is listed", async ({ page }) => {
  await mount(page, "home", [ASSISTANT]);
  await page.getByPlaceholder(/Ask Plutos/).fill("Keep my Downloads tidy");
  await page.keyboard.press("Enter");
  await page.getByRole("button", { name: "Try it once now" }).click();
  const create = (await calls(page)).find((c) => c.call === "home_job_create");
  expect(create).toMatchObject({ args: { job: { schedule: { kind: "manual" } } } });
  const name = create && create.call === "home_job_create" ? create.args.job.name : "";
  await emit(page, { event: "home_jobs", data: { jobs: [job(J1, name)] } });
  await expect.poll(async () => (await calls(page)).some((c) => c.call === "home_job_act")).toBe(true);
});

test("Change it puts the job's words back in the composer", async ({ page }) => {
  await mount(page, "home", [ASSISTANT]);
  await page.getByPlaceholder(/Ask Plutos/).fill("Every morning, summarise my unread notes");
  await page.keyboard.press("Enter");
  await page.getByRole("button", { name: "Change it" }).click();
  await expect(page.getByPlaceholder(/Ask Plutos/)).toHaveValue(/summarise my unread notes/);
});

test("progress events make a card that finishes into a result", async ({ page }) => {
  await mount(page, "home", [ASSISTANT, { event: "home_jobs", data: { jobs: JOBS } }]);
  await emit(page, { event: "home_job_event", data: { id: J1, run: RUN, kind: "progress", text: "Checking the portal", lines: [], step: 2, of: 5, approval: null } });
  const card = page.getByLabel("Assignment watch progress");
  await expect(card).toContainText("Step 2 of 5");
  await emit(page, { event: "home_job_event", data: { id: J1, run: RUN, kind: "result", text: "Nothing is due this week.", lines: [], step: null, of: null, approval: null } });
  await expect(card).toContainText("Finished.");
  await expect(page.getByText("Assignment watch: Nothing is due this week.")).toBeVisible();
});

test("a morning brief event makes a brief card", async ({ page }) => {
  await mount(page, "home", [ASSISTANT, { event: "home_jobs", data: { jobs: JOBS } }]);
  await emit(page, { event: "home_job_event", data: { id: J3, run: RUN, kind: "brief", text: "Here is where things are.", lines: ["1 job is working.", "No calendar is connected yet."], step: null, of: null, approval: null } });
  await expect(page.getByLabel("Your brief")).toContainText("No calendar is connected yet.");
});

test("the thread is saved after a change, within its envelope", async ({ page }) => {
  await mount(page, "home", [ASSISTANT]);
  await page.getByPlaceholder(/Ask Plutos/).fill("hello there");
  await page.keyboard.press("Enter");
  const t = await saved(page);
  expect(t?.v).toBe(1);
  expect(JSON.stringify(t)).toContain("hello there");
});

test("as a side panel only the conversation shows", async ({ page }) => {
  await mount(page, "home", [ASSISTANT, { event: "home_jobs", data: { jobs: JOBS } }, { event: "home_layout", data: { panel: true } }], {
    replies: seeded(),
  });
  await expect(page.getByLabel("Working for you")).toHaveCount(0);
  await expect(page.getByLabel("Conversation")).toBeVisible();
  await expect(page).toHaveScreenshot("home-panel.png");
});

test("offline, no assistant running, and no assistant connected are said plainly", async ({ page }) => {
  await mount(page, "home", [{ event: "home_assistant", data: { mode: "device", name: "", provider: "", person: "", cloud_configured: false, online: false } }]);
  await expect(page.getByText("You're offline. Plutos can still work on this computer.")).toBeVisible();
  await expect(page.getByText(/No assistant is connected/)).toBeVisible();
  await expect(page.getByRole("button", { name: "No assistant connected" })).toBeVisible();
  await emit(page, { event: "indicator", data: { state: { kind: "off", place: null } } as never });
  await expect(page.getByText("Plutos's assistant isn't running.").first()).toBeVisible();
  await page.getByRole("button", { name: "Start it" }).click();
  expect((await calls(page)).some((c) => c.call === "agent_start_assistant")).toBe(true);
});

test("the live session offers Install Plutos OS and an installed one does not", async ({ page }) => {
  await mount(page, "home", [ASSISTANT, { event: "home_install", data: { available: true } }]);
  await expect(page.getByRole("button", { name: "Install Plutos OS" })).toBeVisible();
  await expect(page).toHaveScreenshot("home-install.png");
  const r = await new AxeBuilder({ page }).analyze();
  expect(r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(" ")}`)).toEqual([]);
  await clearCalls(page);
  await page.getByRole("button", { name: "Install Plutos OS" }).click();
  expect(await calls(page)).toContainEqual({ call: "apps_launch", args: { desktop_id: "pikko-install.desktop" } });
  await emit(page, { event: "home_install", data: { available: false } });
  await expect(page.getByRole("button", { name: "Install Plutos OS" })).toHaveCount(0);
});

test("Ctrl Space opens the command bar and / goes to the composer", async ({ page }) => {
  await mount(page, "home", [ASSISTANT]);
  await page.keyboard.press("Control+Space");
  expect(await calls(page)).toContainEqual({ call: "shell_open", args: { target: "command_bar" } });
  await page.keyboard.press("/");
  await expect(page.getByPlaceholder(/Ask Plutos/)).toBeFocused();
});

test("more jobs than fit fold into Show more", async ({ page }) => {
  const many = Array.from({ length: 11 }, (_, n) => job(`aaaaaaaa-aaaa-4aaa-8aaa-${String(n).padStart(12, "0")}`, `Job ${n + 1}`));
  await mount(page, "home", [ASSISTANT, { event: "home_jobs", data: { jobs: many } }]);
  await expect(page.locator(".job")).toHaveCount(8);
  await page.getByRole("button", { name: "Show 3 more" }).click();
  await expect(page.locator(".job")).toHaveCount(11);
});

test("a populated home has no accessibility violations", async ({ page }) => {
  await mount(page, "home", [ASSISTANT, { event: "home_jobs", data: { jobs: JOBS } }], { replies: seeded() });
  await expect(page.getByText("Physics revision plan.xlsx")).toBeVisible();
  const r = await new AxeBuilder({ page }).analyze();
  expect(r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(" ")}`)).toEqual([]);
});

// ------------------------------------------------------------ alarms and timers

const ALARM: HomeClockRow = { id: 3, kind: "alarm", title: "7:00", when: "Weekdays", on: true, name: null };
const TIMER: HomeClockRow = { id: 6, kind: "timer", title: "10 minute timer", when: "Ready at 8:14", on: true, name: "rice" };
const NEXT = "Next alarm in 1 day 22 hours. Keep the lid open.";

const clockSays = (message: string, ...rows: HomeClockRow[]): Event => ({
  event: "home_clock",
  data: { message, rows, place: "device" },
});
const clockRow = (page: Page, title: string) => page.getByRole("list", { name: "Alarms and timers" }).getByRole("listitem").filter({ hasText: title });
const acts = async (page: Page) => (await calls(page)).filter((c) => c.call === "home_clock_act" || c.call === "home_side_panel");

async function say(page: Page, said: string) {
  await page.getByPlaceholder(/Ask Plutos/).fill(said);
  await page.keyboard.press("Enter");
}

test("an alarm, a timer and the list of them are rows in the conversation", async ({ page }) => {
  await mount(page, "home", [ASSISTANT, { event: "home_jobs", data: { jobs: [] } }], { replies: { home_ask: { delayMs: 1000 } } });
  await say(page, "wake me at 7 every weekday");
  await expect(page.getByText("Thinking…")).toBeVisible();
  await emit(page, clockSays(NEXT, ALARM));
  // The rows come before the ask has its answer, which ends "Thinking…".
  await expect(page.getByText("Thinking…")).toHaveCount(0);
  await say(page, "set a timer for 10 minutes for rice");
  await emit(page, clockSays("", TIMER));
  await say(page, "what alarms do I have?");
  await emit(
    page,
    clockSays(
      NEXT,
      ALARM,
      { ...ALARM, id: 4, title: "8:30", when: "Saturday and Sunday", name: "Market" },
      { ...ALARM, id: 5, title: "9:30", when: "Once", on: false },
    ),
  );
  expect((await calls(page)).filter((c) => c.call === "home_ask")).toHaveLength(3); // and none is a job
  await expect(page.getByText("Thinking…")).toHaveCount(0);
  await expect(page.locator(".clock-title")).toHaveText(["7:00, Weekdays", "10 minute timer", "7:00, Weekdays", "8:30, Saturday and Sunday", "9:30, Once"]);
  await expect(page.locator(".clock-text .quiet")).toHaveText([NEXT, "rice. Ready at 8:14", "Market"]);
  await expect(page.locator(".said")).toHaveText([NEXT]);
  await expect(clockRow(page, "9:30").getByRole("button")).toHaveText(["Change"]);
  await expect(page).toHaveScreenshot("home-clock.png");
  const r = await new AxeBuilder({ page }).analyze();
  expect(r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(" ")}`)).toEqual([]);
  // "Change" opens Clock beside the conversation, which is narrow then.
  await emit(page, { event: "home_layout", data: { panel: true } });
  await page.setViewportSize({ width: 380, height: 900 });
  await expect(page).toHaveScreenshot("home-clock-panel.png");
});

test("Change opens an alarm in Clock, and Turn off says when it is off", async ({ page }) => {
  await mount(page, "home", [ASSISTANT, clockSays(NEXT, ALARM), clockSays("", TIMER)]);
  await page.getByRole("button", { name: "Change 7:00, Weekdays" }).click();
  await expect.poll(() => acts(page)).toEqual([
    { call: "home_clock_act", args: { id: 3, kind: "alarm", title: "7:00", act: "change" } },
    { call: "home_side_panel", args: { on: true } },
  ]);
  await clearCalls(page);

  // With keys only. What is pressed goes, so the keyboard goes on beside it.
  await page.getByRole("button", { name: "Turn off 7:00, Weekdays" }).focus();
  await page.keyboard.press("Enter");
  await expect(clockRow(page, "7:00").locator(".clock-acts")).toHaveText("OffChange");
  await expect(page.getByRole("button", { name: "Change 7:00, Weekdays" })).toBeFocused();
  await page.getByRole("button", { name: "Turn off 10 minute timer" }).focus();
  await page.keyboard.press("Enter");
  await expect(clockRow(page, "10 minute timer").locator(".clock-acts")).toHaveText("Stopped");
  await expect(page.getByPlaceholder(/Ask Plutos/)).toBeFocused();
  expect(await acts(page)).toEqual([
    { call: "home_clock_act", args: { id: 3, kind: "alarm", title: "7:00", act: "turn_off" } },
    { call: "home_clock_act", args: { id: 6, kind: "timer", title: "10 minute timer", act: "turn_off" } },
  ]);
  // It is kept like that.
  expect(JSON.stringify(await saved(page))).toContain('"title":"7:00","when":"Weekdays","on":false');
});

test("a row says when there is no such alarm any more, or why it can't be turned off", async ({ page }) => {
  const answers = (reply: unknown) =>
    page.evaluate((r) => {
      window.__mockBridge!.replies.home_clock_act = r as never;
    }, reply);
  await mount(page, "home", [ASSISTANT, clockSays(NEXT, ALARM, TIMER)]);
  const row = clockRow(page, "7:00");
  const off = page.getByRole("button", { name: "Turn off 7:00, Weekdays" });

  await answers({ err: "Alarms aren't working right now." });
  await off.click();
  await expect(page.getByLabel("Notice")).toHaveText("Alarms aren't working right now.");
  await expect(row.getByRole("button")).toHaveText(["Change", "Turn off"]);

  await clearCalls(page);
  await answers({ ok: "gone", delayMs: 200 });
  await off.dblclick();
  await expect(row.locator(".clock-acts")).toHaveText("Not there any more");
  expect(await acts(page)).toHaveLength(1);
  await expect(clockRow(page, "10 minute timer").getByRole("button")).toHaveText(["Change", "Turn off"]);
});

test("an alarm that was set is shown while the next thing is being asked", async ({ page }) => {
  await mount(page, "home", [ASSISTANT], { replies: { home_ask: { delayMs: 60_000 } } });
  await say(page, "wake me at 7");
  await say(page, "find my physics notes");
  await emit(page, clockSays(NEXT, ALARM));
  await expect(clockRow(page, "7:00")).toBeVisible();
  await expect(page.getByText("Thinking…")).toBeVisible();
});

test("Thinking… ends with the newest ask, though an older one is still on its way", async ({ page }) => {
  await mount(page, "home", [ASSISTANT], { replies: { home_ask: { delayMs: 60_000 } } });
  await say(page, "find my physics notes");
  await expect(page.getByText("Thinking…")).toBeVisible();
  await page.evaluate(() => {
    window.__mockBridge!.replies.home_ask = { delayMs: 300 };
  });
  await say(page, "set a timer for 10 minutes for rice");
  await emit(page, clockSays("", TIMER));
  await expect(clockRow(page, "10 minute timer")).toBeVisible();
  await expect(page.getByText("Thinking…")).toHaveCount(0);
});

test("Turn off stops an alarm that rings and keeps its next days, and Change says when one is gone", async ({ page }) => {
  const answers = (reply: unknown) =>
    page.evaluate((r) => {
      window.__mockBridge!.replies.home_clock_act = r as never;
    }, reply);
  const market = { ...ALARM, id: 4, title: "8:30", when: "Saturday and Sunday", name: "Market" };
  await mount(page, "home", [ASSISTANT, clockSays(NEXT, ALARM, market)]);
  await answers({ ok: "stopped" });
  await page.getByRole("button", { name: "Turn off 7:00, Weekdays" }).click();
  await expect(clockRow(page, "7:00").locator(".clock-acts")).toHaveText("StoppedChange");
  await clearCalls(page);
  await answers({ ok: "gone" });
  await page.getByRole("button", { name: "Change 8:30, Saturday and Sunday, Market" }).click();
  await expect(clockRow(page, "8:30").locator(".clock-acts")).toHaveText("Not there any more");
  // Clock doesn't open for one that is gone.
  expect(await acts(page)).toEqual([{ call: "home_clock_act", args: { id: 4, kind: "alarm", title: "8:30", act: "change" } }]);
});

test("rows that look alike have their own names for a screen reader", async ({ page }) => {
  const other: HomeClockRow = { ...TIMER, id: 7, when: "Ready at 8:20", name: null };
  await mount(page, "home", [ASSISTANT, clockSays("", TIMER, other)]);
  const named = (name: string) => page.getByRole("button", { name, exact: true });
  await expect(named("Turn off 10 minute timer, rice, Ready at 8:14")).toHaveCount(1);
  await expect(named("Turn off 10 minute timer, Ready at 8:20")).toHaveCount(1);
  await expect(named("Change 10 minute timer, Ready at 8:20")).toHaveCount(1);
});

test("rows keep all their words at 200 % text, also beside Clock", async ({ page }) => {
  const market = { ...ALARM, id: 4, title: "8:30", when: "Saturday and Sunday", name: "Market with Dr Ramanathan" };
  await mount(page, "home", [
    ASSISTANT,
    clockSays(NEXT, ALARM, market, TIMER),
    { event: "a11y", data: { high_contrast: false, reduce_motion: false, text_scale: 2 } },
  ]);
  await expect.poll(() => page.evaluate(() => getComputedStyle(document.documentElement).fontSize)).toBe("32px");
  // Each piece is whole and within its row, and each row within the window.
  const cut = () =>
    page.evaluate(() => {
      const out: string[] = [];
      for (const li of document.querySelectorAll<HTMLElement>(".clock li")) {
        const row = li.getBoundingClientRect();
        if (row.left < 0 || row.right > document.documentElement.clientWidth + 1) out.push(li.textContent ?? "");
        for (const el of li.querySelectorAll<HTMLElement>(".clock-title, p.quiet, .clock-acts > *")) {
          const r = el.getBoundingClientRect();
          const inside = r.left >= row.left - 1 && r.right <= row.right + 1;
          const whole = el.scrollWidth <= el.clientWidth + 1 && el.scrollHeight <= el.clientHeight + 1;
          if (!inside || !whole) out.push(el.textContent ?? "");
        }
      }
      return out;
    });
  await expect(page.locator(".clock li")).toHaveCount(3);
  await expect.poll(cut).toEqual([]);
  await emit(page, { event: "home_layout", data: { panel: true } });
  await page.setViewportSize({ width: 380, height: 900 });
  await expect.poll(cut).toEqual([]);
});

test("rows come back with the conversation, and a name stays text", async ({ page }) => {
  const name = '<img src=x onerror="window.__pwned = 1"><b>bold</b>';
  const rows = [{ ...ALARM, on: false, name }, { ...TIMER, gone: true }];
  await mount(page, "home", [ASSISTANT], { replies: seeded({ v: 1, items: [{ id: "c1", at: 1, kind: "clock", text: "", rows }] }) });
  await expect(clockRow(page, "7:00").locator("bdi")).toHaveText(name);
  await expect(page.locator(".clock-acts")).toHaveText(["OffChange", "Not there any more"]);
  expect(await page.evaluate(() => "__pwned" in window)).toBe(false);
});

test("asking for an alarm never makes a job, and other things still do", () => {
  const shared = new URL("../../../core/pikko-agent/tests/data/clock_sentences.json", import.meta.url);
  const { about, not_for_clock, ...forClock } = JSON.parse(readFileSync(shared, "utf8")) as Record<string, (string | { said: string })[]>;
  expect(about && not_for_clock).toBeTruthy();
  for (const s of Object.values(forClock).flat()) {
    const said = typeof s === "string" ? s : s.said;
    expect(draftFrom(said), said).toBeNull();
  }
  for (const said of ["every weekday at 7, sort my downloads", "remind me every day at 9 to drink water", "Every morning, set up an alarming report"]) {
    expect(draftFrom(said), said).not.toBeNull();
  }
});

test("the menu bar says how many jobs run", async ({ page }) => {
  await mount(page, "menubar", [{ event: "jobs_running", data: { running: 2, waiting: 0 } }]);
  await expect(page.getByText("2 jobs running")).toBeVisible();
  await emit(page, { event: "jobs_running", data: { running: 0, waiting: 0 } });
  await expect(page.getByText("2 jobs running")).toHaveCount(0);
});
