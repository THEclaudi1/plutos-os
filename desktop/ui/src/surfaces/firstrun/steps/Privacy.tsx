// "Privacy": a switch for the location (weather only), the system's time
// zone read-only, and the crash-report promise.
import { call } from "../../../lib/bridge";
import type { StepProps } from "./types";

export const PRIVACY_TITLE = "Privacy";
const CRASH_NOTE = "Crash reports stay on this computer.";

export function Privacy({ view, run }: StepProps) {
  const on = view.location === true;
  return (
    <>
      <button
        type="button"
        role="switch"
        class="switch-row"
        data-part="location"
        aria-checked={on ? "true" : "false"}
        onClick={() => run(call({ call: "first_run_location", args: { on: !on } }))}
      >
        <span class="switch-label">Use my location for weather</span>
        <span class="switch" aria-hidden="true" />
      </button>
      <p class="body" data-part="time-zone">
        {`Time zone: ${view.time_zone}`}
      </p>
      <p class="body" data-part="crash-note">
        {CRASH_NOTE}
      </p>
    </>
  );
}
