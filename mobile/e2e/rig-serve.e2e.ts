// Not a test: it serves the real pikko-linkd + plutos-relay rig for the
// emulator flow in paired.yaml. e2e/run-paired.sh runs it (jest.e2e.config.js).
//   E2E_DIR   a folder shared with the script
//   writes    E2E_DIR/port (the relay's port), E2E_DIR/link (the pairing link,
//             as a bare fragment in a safe character set: see typeableLink),
//             E2E_DIR/paired (once the pairing was allowed)
//   stops     when E2E_DIR/stop exists
import { existsSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Rig, waitFor } from "../tests/interop/rig";
import { typeableLink } from "./typeable";

const dir = process.env.E2E_DIR ?? "";

it("serves the rig until told to stop", async () => {
  if (!dir) throw new Error("E2E_DIR is not set");
  const rig = await Rig.start();
  try {
    const port = new URL(rig.relayUrl).port;
    writeFileSync(join(dir, "port"), port);
    // The relay address in the link is already 127.0.0.1 (the emulator reaches it with adb reverse).
    writeFileSync(join(dir, "link"), typeableLink(await rig.qrFragment()));

    // The phone asks to pair; the computer shows its code; allow it.
    let shown: Record<string, any> = {};
    await waitFor(
      "the pairing request",
      async () => {
        shown = await rig.control({ cmd: "pair_status" });
        return shown.state === "request";
      },
      600_000,
    );
    if (!(await rig.allow(String(shown.code)))) throw new Error("the link did not allow the pairing");
    writeFileSync(join(dir, "paired"), "");

    // When the phone sends a task, show a question, as a real computer would.
    await waitFor("the phone's task", () => rig.agentd.phoneRequests().some((r) => r.request.type === "do" || r.request.type === "ask"), 600_000);
    const q = { id: "e2e-question", summary: "Delete 5 files?", details: ["old.iso"], approve_label: "Delete", where: "device" };
    rig.agentd.questions.push(q);
    rig.agentd.emit({ type: "question", data: { id: q.id, summary: q.summary, approve_label: q.approve_label, where: q.where, expires_in_secs: 600 } });

    await waitFor("the stop file", () => existsSync(join(dir, "stop")), 1_700_000);
  } finally {
    await rig.stop();
  }
});
