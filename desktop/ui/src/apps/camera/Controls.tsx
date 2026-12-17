// The shutter for photo and video. A real button: Space and Enter both press it.
import { useState } from "preact/hooks";
import { appCall } from "../../lib/appbridge";
import { type CamState, words } from "./types";

interface Props {
  mode: "photo" | "video";
  state: CamState;
  ready: boolean;
  onSaved(text: string): void;
  onError(text: string): void;
}

export function Controls({ mode, state, ready, onSaved, onError }: Props) {
  const [busy, setBusy] = useState(false);
  const recording = state.kind === "recording";

  const press = () => {
    if (busy || !ready) return;
    setBusy(true);
    appCall({ call: "camera_shutter" }).then(
      (r) => {
        setBusy(false);
        const reply = r as { file?: string; recording?: boolean } | null;
        if (mode === "photo" && reply?.file) onSaved(`Saved ${reply.file} in Pictures, Camera.`);
        else if (reply?.recording === false && reply.file) onSaved(`Saved ${reply.file} in Videos.`);
      },
      (e: unknown) => {
        setBusy(false);
        onError(words(e));
      },
    );
  };

  const label = mode === "photo" ? "Take photo" : recording ? "Stop recording" : "Start recording";
  return (
    <div class="cam-row">
      <button
        type="button"
        class={`cam-shutter${recording ? " cam-rec" : ""}`}
        onClick={press}
        disabled={!ready || busy}
        aria-label={label}
        aria-pressed={mode === "video" ? recording : undefined}
      >
        {label}
      </button>
      {recording ? (
        <span class="cam-time" role="timer" aria-label="Recording time">
          {state.text}
        </span>
      ) : null}
    </div>
  );
}
