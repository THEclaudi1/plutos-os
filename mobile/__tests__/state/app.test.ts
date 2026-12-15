jest.mock("react-native-keychain", () => ({}));
jest.mock("react-native-device-info", () => ({ getDeviceName: async () => "Test phone" }));

import { App, type Deps } from "../../src/state/app";
import type { Ev } from "../../src/link/protocol";

function deps(over: Partial<Deps> = {}): Deps & { clock: { t: number } } {
  const clock = { t: 1_000_000 };
  return {
    load: async () => null,
    save: async () => {},
    forget: async () => {},
    now: () => clock.t,
    online: () => true,
    deviceName: async () => "Test phone",
    approvalKey: {
      create: async () => "",
      sign: async () => ({ ok: false, error: "unavailable" }),
      remove: async () => {},
    },
    clock,
    ...over,
  };
}

const emit = (app: App, ev: Ev) => (app as unknown as { onEvent(e: Ev): void }).onEvent(ev);
const room = "00112233445566778899aabbccddeeff";
const link = `#v=1&r=${room}&k=${"a".repeat(64)}&s=${"b".repeat(64)}&u=wss%3A%2F%2Frelay.example`;

describe("starting", () => {
  it("shows the welcome screen when nothing is paired", async () => {
    const app = new App(deps());
    await app.init();
    expect(app.get().boot).toEqual({ name: "welcome" });
  });
  it("goes back to welcome, and forgets, when the stored record is damaged", async () => {
    const rec = { version: 2, linkKey: "x", approvalKey: "", computerKey: "A".repeat(43) + "=", room, relay: "wss://r", computerName: "PC", level: "view_only", pairedAt: 0 } as const;
    const forget = jest.fn(async () => {});
    const app = new App(deps({ load: async () => ({ ...rec }), forget }));
    await app.init();
    expect(app.get().boot).toEqual({ name: "welcome" });
    expect(forget).toHaveBeenCalled();
  });
  it("takes a scanned link, with or without the address in front", () => {
    const app = new App(deps());
    app.useScannedLink(`https://phone.example/pair${link}`);
    expect(app.get().boot).toEqual({ name: "invite", replaces: undefined });
    const bare = new App(deps());
    bare.useScannedLink(link);
    expect(bare.get().boot.name).toBe("invite");
  });
  it("says so when the scanned text can't be read", () => {
    const other = new App(deps());
    other.useScannedLink("hello");
    expect(other.get().boot).toEqual({ name: "welcome", problem: "unreadable" });
    const broken = new App(deps());
    broken.useScannedLink("https://x/pair#v=1&r=zz");
    expect(broken.get().boot).toEqual({ name: "welcome", problem: "unreadable" });
  });
  it("starts demo off and names the phone from the device", async () => {
    const app = new App(deps());
    expect(app.get().demo).toBe(false);
    await app.init();
    expect(app.get().phoneName).toBe("Test phone");
  });
});

describe("steps from the computer", () => {
  it("a screen task shows each step, marks earlier ones done, and finishes", () => {
    const app = new App(deps());
    (app as unknown as { set(p: object): void }).set({ tasks: [{ id: "t1", text: "x", at: 0, mode: "do", status: "working", steps: [] }] });
    emit(app, { type: "progress", data: { phase: "running", step: 1, text: "Opening settings" } });
    emit(app, { type: "progress", data: { phase: "running", step: 2, text: "Finding the page" } });
    let t = app.get().tasks[0]!;
    expect(t.steps).toEqual([
      { n: 1, text: "Opening settings", done: true },
      { n: 2, text: "Finding the page", done: false },
    ]);
    // The same step with new words updates it in place.
    emit(app, { type: "progress", data: { phase: "running", step: 2, text: "Finding the Wi-Fi page" } });
    expect(app.get().tasks[0]!.steps[1]!.text).toBe("Finding the Wi-Fi page");
    emit(app, { type: "progress", data: { phase: "done", step: 2, text: "All done" } });
    t = app.get().tasks[0]!;
    expect(t.status).toBe("done");
    expect(t.steps.every((s) => s.done)).toBe(true);
    expect(t.result).toBe("All done");
  });
  it("shows what was started on the computer, and ignores a finish with nothing running", () => {
    const app = new App(deps());
    emit(app, { type: "progress", data: { phase: "done", step: 0, text: "" } });
    expect(app.get().tasks).toHaveLength(0);
    emit(app, { type: "progress", data: { phase: "running", step: 1, text: "Opening a file" } });
    expect(app.get().tasks[0]).toMatchObject({ mode: "computer", status: "working", text: "Started on your computer" });
  });
  it("gave up, stopped and the limit are told plainly", () => {
    for (const [phase, status] of [["gave_up", "failed"], ["stopped", "stopped"], ["limit_reached", "failed"]] as const) {
      const app = new App(deps());
      emit(app, { type: "progress", data: { phase: "running", step: 1, text: "a" } });
      emit(app, { type: "progress", data: { phase, step: 1, text: "" } });
      expect(app.get().tasks[0]!.status).toBe(status);
      expect(app.get().tasks[0]!.result).toBeTruthy();
    }
  });
});

describe("questions", () => {
  const q = { id: "q1", summary: "Delete 5 files?", details: ["a"], approve_label: "Delete", where: "device" as const, expires_in_secs: 600 };
  it("opens with the computer's own wording, and closes when answered anywhere", () => {
    const d = deps();
    const app = new App(d);
    emit(app, { type: "question", data: q });
    expect(app.get().questions[0]).toMatchObject({ id: "q1", approveLabel: "Delete", where: "device", deadline: d.clock.t + 600_000 });
    emit(app, { type: "question", data: { ...q, summary: "Delete 5 files? (updated)" } });
    expect(app.get().questions).toHaveLength(1);
    emit(app, { type: "question_closed", data: { id: "q1", how: "approved" } });
    expect(app.get().questions).toHaveLength(0);
  });
  it("falls back to 'Do it' and drops a question after its ten minutes", () => {
    jest.useFakeTimers();
    const d = deps();
    const app = new App(d);
    emit(app, { type: "question", data: { id: "q2", summary: "Sure?", expires_in_secs: 5 } });
    expect(app.get().questions[0]!.approveLabel).toBe("Do it");
    d.clock.t += 6000;
    (app as unknown as { prune(): void }).prune();
    expect(app.get().questions).toHaveLength(0);
    jest.useRealTimers();
  });
});

describe("demo mode", () => {
  it("starts with a pretend computer and leaves without storing anything", async () => {
    const save = jest.fn(async () => {});
    const app = new App(deps({ save }));
    await app.init();
    app.startDemo();
    expect(app.get().demo).toBe(true);
    expect(app.get().boot.name).toBe("main");
    expect(app.get().computerName).toBe("Demo computer");
    await app.leaveDemo();
    expect(app.get().demo).toBe(false);
    expect(app.get().boot).toEqual({ name: "welcome" });
    expect(await app.deps.load()).toBeNull();
    expect(save).not.toHaveBeenCalled();
    app.dispose();
  });
  it("runs a demo task through to a question and shows the sample screen", async () => {
    jest.useFakeTimers();
    const app = new App(deps());
    await app.init();
    app.startDemo();
    await app.sendTask("make my timetable", "do");
    jest.advanceTimersByTime(3 * 1200);
    expect(app.get().tasks[0]!.steps.length).toBe(3);
    expect(app.get().questions[0]!.summary).toBe("Delete 5 files?");
    await app.refreshScreen();
    expect(app.get().shot.status).toBe("ready");
    await app.answer(app.get().questions[0]!.id, true);
    expect(app.get().questions).toEqual([]);
    expect(app.get().tasks[0]!.status).toBe("done");
    app.dispose();
    jest.useRealTimers();
  });
});

describe("answering with the approval key", () => {
  const q = { id: "11111111-2222-3333-4444-555555555555", summary: "Delete 5 files?", expires_in_secs: 600 };
  const rec = { version: 2, linkKey: "x", approvalKey: "AA==", computerKey: "A".repeat(43) + "=", room, relay: "wss://r", computerName: "PC", level: "view_and_approve", pairedAt: 0 } as const;
  type Sign = (m: string, r: string) => Promise<{ ok: true; sig: string } | { ok: false; error: "cancelled" | "invalidated" | "unavailable" }>;
  function setup(sign: Sign) {
    const request = jest.fn(async () => ({ ok: true as const, res: { type: "done", data: { message: "ok" } } }));
    const d = deps({ approvalKey: { create: async () => "", sign, remove: async () => {} } });
    const app = new App(d);
    (app as unknown as { rec: unknown }).rec = { ...rec };
    (app as unknown as { client: unknown }).client = { request, start() {}, stop() {}, nudge() {}, state: "live" };
    emit(app, { type: "question", data: q });
    return { app, request };
  }
  it("signs the answer for this room and question, and sends the signature", async () => {
    const sign = jest.fn<ReturnType<Sign>, Parameters<Sign>>(async () => ({ ok: true, sig: "SIG" }));
    const { app, request } = setup(sign);
    await app.answer(q.id, true);
    expect(sign).toHaveBeenCalledWith(`plutos-answer:v2:${room}:${q.id}:approve`, "Delete 5 files?");
    expect(request).toHaveBeenCalledWith({ type: "approve", id: q.id, sig: "SIG" });
    emit(app, { type: "question", data: q });
    await app.answer(q.id, false);
    expect(sign).toHaveBeenLastCalledWith(`plutos-answer:v2:${room}:${q.id}:decline`, "Delete 5 files?");
  });
  it("sends nothing and shows no error when the person cancels the prompt", async () => {
    const { app, request } = setup(async () => ({ ok: false, error: "cancelled" }));
    await app.answer(q.id, true);
    expect(request).not.toHaveBeenCalled();
    const got = app.get().questions[0]!;
    expect(got.busy).toBeUndefined();
    expect(got.error).toBeUndefined();
  });
  it("says to pair again when the fingerprint or face settings changed", async () => {
    const { app, request } = setup(async () => ({ ok: false, error: "invalidated" }));
    await app.answer(q.id, true);
    expect(request).not.toHaveBeenCalled();
    expect(app.get().questions[0]).toMatchObject({ error: "Your phone's security settings changed. Pair this phone again." });
    expect(app.get().questions[0]!.busy).toBeUndefined();
  });
  it("says to try again when the key is unavailable", async () => {
    const { app } = setup(async () => ({ ok: false, error: "unavailable" }));
    await app.answer(q.id, true);
    expect(app.get().questions[0]).toMatchObject({ error: "Your phone couldn't confirm it's you. Try again." });
  });
  it("treats a prompt that never returns as unavailable after two minutes", async () => {
    jest.useFakeTimers();
    const { app, request } = setup(() => new Promise(() => {}));
    const done = app.answer(q.id, true);
    await jest.advanceTimersByTimeAsync(119_000);
    expect(app.get().questions[0]!.busy).toBe("approve");
    await jest.advanceTimersByTimeAsync(2_000);
    await done;
    expect(request).not.toHaveBeenCalled();
    expect(app.get().questions[0]).toMatchObject({ error: "Your phone couldn't confirm it's you. Try again." });
    jest.useRealTimers();
  });
});

describe("forgetting", () => {
  it("removes the approval key, and still forgets when that fails", async () => {
    const forget = jest.fn(async () => {});
    const remove = jest.fn(async () => {
      throw new Error("keystore");
    });
    const app = new App(deps({ forget, approvalKey: { create: async () => "", sign: async () => ({ ok: false, error: "unavailable" }), remove } }));
    await app.forget();
    expect(remove).toHaveBeenCalled();
    expect(forget).toHaveBeenCalled();
    expect(app.get().boot).toEqual({ name: "welcome" });
  });
});

describe("pairing", () => {
  it("stores the key the approval key made", async () => {
    // Pairing itself is covered by the interop rig; here the key must be made first and stored.
    const create = jest.fn(async () => "BASE64POINT");
    const app = new App(deps({ approvalKey: { create, sign: async () => ({ ok: false, error: "unavailable" }), remove: async () => {} } }));
    app.useScannedLink(link);
    await app.startPairing();
    expect(create).toHaveBeenCalled();
  });
  it("tells the person when making the key fails", async () => {
    const { ApprovalKeyError } = jest.requireActual("../../src/native/approvalKey");
    const app = new App(deps({ approvalKey: { create: async () => { throw new ApprovalKeyError("unavailable"); }, sign: async () => ({ ok: false, error: "unavailable" }), remove: async () => {} } }));
    app.useScannedLink(link);
    await app.startPairing();
    expect(app.get().boot).toMatchObject({ name: "pair-failed" });
  });
});
