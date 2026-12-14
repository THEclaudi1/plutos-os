// "On-device model": words only (the host's `model_note`). No choices, no
// progress bar, no Skip: nothing is downloaded or asked here.
import type { StepProps } from "./types";

export const MODEL_TITLE = "On-device model";

export function Model({ view }: StepProps) {
  return (
    <p class="body" data-part="model-note">
      {view.model_note}
    </p>
  );
}
