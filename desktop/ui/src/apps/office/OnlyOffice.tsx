// "Edit in OnlyOffice": the hand-off button Docs, Sheets and Slides share.
//
// The page names a step (check, open, install) and nothing else; the host
// module picks the file, the programs and their arguments. The button is not
// shown at all where OnlyOffice isn't offered (not an x86_64 computer). A
// click first says what will happen ("This opens a copy"); only then is the
// document saved and a copy opened. If OnlyOffice isn't installed, the host
// says so and the page asks; Install only opens the App store on OnlyOffice's
// page, where the normal install and its dock approval run. Everything the
// host says is shown as text.
import { useEffect, useState } from "preact/hooks";
import type { HandoffStep } from "../../gen/apps/HandoffStep";
import "./onlyoffice.css";

export const OPENS_A_COPY =
  "This opens a copy in OnlyOffice. Changes you make there are not saved back to your document.";
export const INSTALL_QUESTION = "Heavy editing uses OnlyOffice. It's about 400 MB. Install it?";

interface Props {
  /** Runs one hand-off step on the host (`<app>_edit_in_only_office`). */
  run(step: HandoffStep): Promise<unknown>;
  /** Saves first when needed; false means the person cancelled or it failed. */
  beforeOpen(): Promise<boolean>;
  /** Class of the button, so it looks like its neighbours. */
  buttonClass: string;
  disabled?: boolean;
  /** Says something in the app's own notice line. */
  onNotice(text: string, bad: boolean): void;
  /** Turns a host error into words. */
  words(e: unknown): string;
}

type Stage = "idle" | "confirm" | "install";

export function OnlyOfficeButton(p: Props) {
  const [available, setAvailable] = useState(false);
  const [stage, setStage] = useState<Stage>("idle");
  const [question, setQuestion] = useState(INSTALL_QUESTION);

  useEffect(() => {
    let live = true;
    p.run("check")
      .then((r) => {
        if (live) setAvailable((r as { available?: boolean }).available === true);
      })
      .catch(() => {
        if (live) setAvailable(false);
      });
    return () => {
      live = false;
    };
  }, []);

  if (!available) return null;

  const open = async () => {
    setStage("idle");
    try {
      if (!(await p.beforeOpen())) return;
      const r = (await p.run("open")) as { state?: string; text?: string };
      if (r.state === "not_installed") {
        setQuestion(typeof r.text === "string" && r.text ? r.text : INSTALL_QUESTION);
        setStage("install");
      } else {
        p.onNotice("Opened a copy in OnlyOffice.", false);
      }
    } catch (e) {
      p.onNotice(p.words(e), true);
    }
  };

  const install = async () => {
    setStage("idle");
    try {
      await p.run("install");
      p.onNotice("The App store is open on OnlyOffice. Install it there.", false);
    } catch (e) {
      p.onNotice(p.words(e), true);
    }
  };

  return (
    <span class="onlyoffice">
      <button
        type="button"
        class={p.buttonClass}
        aria-disabled={p.disabled ? "true" : undefined}
        onClick={() => {
          if (!p.disabled) setStage("confirm");
        }}
      >
        Edit in OnlyOffice
      </button>
      {stage === "confirm" && (
        <span class="onlyoffice-panel" role="group" aria-label="Edit in OnlyOffice">
          <span class="onlyoffice-text">{OPENS_A_COPY}</span>
          <button type="button" class={p.buttonClass} onClick={() => void open()}>
            Open a copy
          </button>
          <button type="button" class={p.buttonClass} onClick={() => setStage("idle")}>
            Cancel
          </button>
        </span>
      )}
      {stage === "install" && (
        <span class="onlyoffice-panel" role="group" aria-label="Install OnlyOffice">
          <span class="onlyoffice-text">{question}</span>
          <button type="button" class={p.buttonClass} onClick={() => void install()}>
            Install
          </button>
          <button type="button" class={p.buttonClass} onClick={() => setStage("idle")}>
            Not now
          </button>
        </span>
      )}
    </span>
  );
}
