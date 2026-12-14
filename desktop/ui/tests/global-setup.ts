// Builds dist/ once before the tests, so they always run the current source
// (with the test page, as the rig's build is: PIKKO_UI_TESTPAGE=1).
import { execFileSync } from "node:child_process";
import { resolve } from "node:path";

export default function globalSetup() {
  execFileSync(process.execPath, ["build.mjs"], {
    cwd: resolve(import.meta.dirname, ".."),
    stdio: "inherit",
    env: { ...process.env, PIKKO_UI_TESTPAGE: "1" },
  });
}
