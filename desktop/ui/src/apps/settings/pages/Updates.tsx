// Updates & recovery: follows the updater port. While there is no updater the
// page says one plain sentence and nothing else. When there is one: how
// updates are installed, the overnight window (steppers, the start always at
// least an hour before the end), the updates waiting with "What's new", the
// history with "Go back to before this update" (asked first, in the page), why
// updates are safe here, and a bigger upgrade when one is on offer. Going back
// to the Ubuntu desktop is not offered here. All text comes from the computer
// and is shown as plain text.
import { useCallback, useEffect, useRef, useState } from "preact/hooks";
import type { UpdateMode } from "../../../gen/apps/UpdateMode";
import type { UpdateRecordView } from "../../../gen/apps/UpdateRecordView";
import type { UpdatesReply } from "../../../gen/apps/UpdatesReply";
import { appCall } from "../../../lib/appbridge";
import "./small.css";

const words = (e: unknown): string => (e instanceof Error ? e.message : String(e));

const ROLLBACK_ASK =
  "Your files and apps stay as they are. Only the system goes back. You will restart once.";

const MODES: { id: UpdateMode; label: string; note: string }[] = [
  { id: "automatic", label: "Automatic", note: "Updates install by themselves overnight." },
  { id: "tell_me", label: "Tell me first", note: "Plutos finds updates and waits for you to say go." },
  { id: "manual", label: "Manual", note: "Plutos looks for updates only when you ask." },
];

/** "1 AM", "12 PM", "11 PM". */
export function hourWords(h: number): string {
  const suffix = h < 12 ? "AM" : "PM";
  const twelve = h % 12 === 0 ? 12 : h % 12;
  return `${twelve} ${suffix}`;
}

/** The window after one stepper press: the start stays at least an hour
 *  before the end, and both stay inside the day. */
export function stepWindow(
  from: number,
  to: number,
  which: "from" | "to",
  delta: 1 | -1,
): [number, number] {
  if (which === "from") return [Math.max(0, Math.min(from + delta, to - 1)), to];
  return [from, Math.min(23, Math.max(to + delta, from + 1))];
}

function Stepper({
  label,
  hour,
  onStep,
  disabled,
}: {
  label: string;
  hour: number;
  onStep: (d: 1 | -1) => void;
  disabled: boolean;
}) {
  return (
    <div class="small-row" role="group" aria-label={label}>
      <span class="small-name">{label}</span>
      <button
        type="button"
        class="small-button"
        aria-label={`${label}: one hour earlier`}
        disabled={disabled}
        onClick={() => onStep(-1)}
      >
        −
      </button>
      <span class="small-value" role="status">
        {hourWords(hour)}
      </span>
      <button
        type="button"
        class="small-button"
        aria-label={`${label}: one hour later`}
        disabled={disabled}
        onClick={() => onStep(1)}
      >
        +
      </button>
    </div>
  );
}

export function Updates() {
  const [info, setInfo] = useState<UpdatesReply | null>(null);
  const [ask, setAsk] = useState<UpdateRecordView | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const keep = useRef<HTMLButtonElement>(null);

  const fail = useCallback((e: unknown) => setError(words(e)), []);

  const send = useCallback(
    (call: Parameters<typeof appCall>[0]) => {
      setError(null);
      setBusy(true);
      return appCall(call)
        .then((r) => setInfo(r as UpdatesReply), fail)
        .finally(() => setBusy(false));
    },
    [fail],
  );

  useEffect(() => {
    void send({ call: "updates_info" });
  }, [send]);

  useEffect(() => {
    if (ask) keep.current?.focus();
  }, [ask]);

  const step = (which: "from" | "to", d: 1 | -1) => {
    if (!info) return;
    const [from, to] = stepWindow(info.window_from_hour, info.window_to_hour, which, d);
    if (from === info.window_from_hour && to === info.window_to_hour) return;
    void send({ call: "updates_set_window", args: { from_hour: from, to_hour: to } });
  };

  const confirmRollback = () => {
    const rec = ask;
    setAsk(null);
    if (rec) void send({ call: "updates_rollback", args: { id: rec.id } });
  };

  return (
    <main class="small" aria-label="Updates and recovery">
      {error ? (
        <p class="small-error" role="alert">
          {error}
        </p>
      ) : null}
      {info && !info.available ? (
        <section aria-labelledby="updates-h">
          <h2 id="updates-h">Updates</h2>
          <p class="small-note" role="status">
            {info.words}
          </p>
        </section>
      ) : null}
      {info?.available ? (
        <>
          <section aria-labelledby="updates-mode-h">
            <h2 id="updates-mode-h">How updates are installed</h2>
            <div role="radiogroup" aria-labelledby="updates-mode-h">
              {MODES.map((m) => (
                <label key={m.id} class="small-row">
                  <input
                    type="radio"
                    name="update-mode"
                    checked={info.mode === m.id}
                    disabled={busy}
                    onChange={() => void send({ call: "updates_set_mode", args: { mode: m.id } })}
                  />
                  <span class="small-name">{m.label}</span>
                  <span class="small-value">{m.note}</span>
                </label>
              ))}
            </div>
          </section>
          <section aria-labelledby="updates-window-h">
            <h2 id="updates-window-h">Overnight window</h2>
            <p class="small-note">Updates that install by themselves wait for this time.</p>
            <Stepper
              label="Start"
              hour={info.window_from_hour}
              disabled={busy}
              onStep={(d) => step("from", d)}
            />
            <Stepper
              label="End"
              hour={info.window_to_hour}
              disabled={busy}
              onStep={(d) => step("to", d)}
            />
          </section>
          <section aria-labelledby="updates-list-h">
            <h2 id="updates-list-h">Waiting to install</h2>
            {info.pending.length === 0 ? (
              <p class="small-note">Everything is up to date.</p>
            ) : (
              <ul class="small-list" aria-label="Updates waiting">
                {info.pending.map((u) => (
                  <li key={u.id} class="small-item">
                    <div class="small-row">
                      <span class="small-name">{u.name}</span>
                      <span class="small-value">{u.size_words}</span>
                    </div>
                    {u.whats_new ? (
                      <details class="small-note">
                        <summary>What's new</summary>
                        <p>{u.whats_new}</p>
                      </details>
                    ) : null}
                  </li>
                ))}
              </ul>
            )}
          </section>
          <section aria-labelledby="updates-history-h">
            <h2 id="updates-history-h">History</h2>
            <p class="small-note">{info.safety_words}</p>
            {info.history.length === 0 ? (
              <p class="small-note">Nothing has been installed yet.</p>
            ) : (
              <ul class="small-list" aria-label="Installed updates">
                {info.history.map((r) => (
                  <li key={r.id} class="small-item">
                    <div class="small-row">
                      <span class="small-name">{r.name}</span>
                      <span class="small-value">{r.when}</span>
                    </div>
                    {r.can_go_back ? (
                      <div class="small-buttons">
                        <button
                          type="button"
                          class="small-button"
                          disabled={busy}
                          onClick={() => setAsk(r)}
                        >
                          Go back to before this update
                        </button>
                      </div>
                    ) : null}
                  </li>
                ))}
              </ul>
            )}
            {ask ? (
              <div
                class="small-ask"
                role="alertdialog"
                aria-labelledby="updates-ask-h"
                aria-describedby="updates-ask-d"
              >
                <p id="updates-ask-h" class="small-ask-h">
                  Go back to before {ask.name}?
                </p>
                <p id="updates-ask-d" class="small-note">
                  {ROLLBACK_ASK}
                </p>
                <div class="small-buttons">
                  <button type="button" class="small-button" onClick={confirmRollback}>
                    Go back and restart
                  </button>
                  <button type="button" class="small-button" ref={keep} onClick={() => setAsk(null)}>
                    Keep things as they are
                  </button>
                </div>
              </div>
            ) : null}
          </section>
          <section aria-labelledby="updates-safe-h">
            <h2 id="updates-safe-h">Why updates are safe here</h2>
            <ol class="small-note">
              {info.safe_steps.map((s) => (
                <li key={s}>{s}</li>
              ))}
            </ol>
          </section>
          {info.major ? (
            <section aria-labelledby="updates-major-h">
              <h2 id="updates-major-h">{info.major.title}</h2>
              <p class="small-note">{info.major.words}</p>
            </section>
          ) : null}
        </>
      ) : null}
    </main>
  );
}
