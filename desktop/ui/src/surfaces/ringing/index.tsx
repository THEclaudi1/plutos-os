// What rings, and what was missed: a white card at the top of the main screen, over everything,
// full-screen windows too (docs/superpowers/specs/2026-12-17-clock-design.md). The host sends
// `ringing`: a row for each alarm and timer, alarms first, and a sentence for each one that was
// missed, which makes no sound and stays until OK. With nothing left the host closes the window.
//
// - The card never takes the keyboard. Super+P puts it here (`keyboard_focus`), on the first Stop;
//   Esc gives it back and stops nothing (the host sees Esc first, in case this page is stuck).
// - The assistant can't press it: the card is protected (lib/protect.ts).
// - A name is the person's own text, a text node only.
import { render } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import "../../lib/base.css";
import { startMotion } from "../../lib/motion";
import "./ringing.css";
import { call, on } from "../../lib/bridge";
import { Button } from "../../lib/components/Button";
import { ARM_MS, LATER } from "../../lib/ringing";
import type { Call } from "../../gen/Call";
import type { RingingView } from "../../gen/RingingView";
import type { RingView } from "../../gen/RingView";

/** Room below the card for its shadow. */
const SHADOW = 94;

/** "Alarm, 7:00, Yoga." */
const aloud = (r: RingView) => `${[r.label, r.time, r.name].filter(Boolean).join(", ")}.`;

function Ringing() {
  const [{ rings, missed }, setView] = useState<RingingView>({ rings: [], missed: [] });
  const [armed, setArmed] = useState(false);
  const [error, setError] = useState("");
  const cardRef = useRef<HTMLDivElement>(null);
  const firstRef = useRef<HTMLButtonElement>(null);
  /** Whether the host gave the card the keyboard. */
  const held = useRef(false);
  const shown = JSON.stringify([rings, missed]);
  const empty = rings.length + missed.length === 0;

  useEffect(() => {
    const letGo = () => {
      held.current = false;
      if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    };
    const offs = [
      // Nothing left: the card stays as it was while its window goes.
      on("ringing", (v) => {
        if (v.rings.length + v.missed.length > 0) setView(v);
      }),
      on("keyboard_focus", () => {
        held.current = true;
        firstRef.current?.focus();
      }),
      on("keyboard_released", letGo),
    ];
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      letGo();
      call({ call: "surface_release_keyboard" }).catch(() => undefined);
    };
    window.addEventListener("keydown", onKey);
    call({ call: "surface_set_input_rects", args: { rects: [] } }).catch(() => undefined);
    call({ call: "surface_ready" }).catch(() => undefined);
    return () => {
      offs.forEach((off) => off());
      window.removeEventListener("keydown", onKey);
    };
  }, []);

  useLayoutEffect(() => {
    setError("");
    setArmed(false);
    const t = window.setTimeout(() => setArmed(true), ARM_MS);
    // The button that had the keyboard went with its row.
    if (held.current && !cardRef.current?.contains(document.activeElement)) firstRef.current?.focus();
    return () => window.clearTimeout(t);
  }, [shown]);

  // Where the card takes clicks (where it rests, not where its way in has it now), and the height
  // it needs.
  useLayoutEffect(() => {
    const card = cardRef.current;
    if (!card) return;
    const report = () => {
      const rect = { x: card.offsetLeft, y: card.offsetTop, width: card.offsetWidth, height: card.offsetHeight };
      call({ call: "surface_set_input_rects", args: { rects: [rect] } }).catch(() => undefined);
      call({ call: "surface_request_height", args: { px: rect.y + rect.height + SHADOW } }).catch(() => undefined);
    };
    const sizes = new ResizeObserver(report);
    sizes.observe(card);
    return () => sizes.disconnect();
  }, [empty]);

  const send = (c: Call) => {
    setError("");
    call(c).catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)));
  };
  const answer = (id: number, how: (typeof LATER)["alarm"]["answer"]) =>
    send({ call: "ringer_answer", args: { id, answer: how } });

  return (
    <>
      {!empty && (
        <div class="card" ref={cardRef} data-pikko-protected="" role="region" aria-label="Alarms and timers">
          {rings.length > 0 && (
            <ul class="rings">
              {rings.map((r, i) => (
                <li key={r.id}>
                  <p class="what" id={`ring-${r.id}`}>
                    <span class="time">{r.time}</span> <span dir="auto">{r.name ?? r.label}</span>
                  </p>
                  <Button
                    busy={!armed}
                    aria-describedby={`ring-${r.id}`}
                    onClick={() => answer(r.id, LATER[r.kind].answer)}
                  >
                    {LATER[r.kind].words}
                  </Button>
                  <Button
                    primary={i === 0}
                    class={i === 0 ? undefined : "soft"}
                    btnRef={i === 0 ? firstRef : undefined}
                    busy={!armed}
                    aria-describedby={`ring-${r.id}`}
                    onClick={() => answer(r.id, "stop")}
                  >
                    Stop
                  </Button>
                </li>
              ))}
            </ul>
          )}
          {missed.length > 0 && (
            <div class="missed">
              <ul>
                {missed.map((m) => (
                  <li key={m.id}>{m.text}</li>
                ))}
              </ul>
              <Button
                class="soft"
                btnRef={rings.length === 0 ? firstRef : undefined}
                busy={!armed}
                onClick={() => send({ call: "ringer_dismiss", args: { ids: missed.map((m) => m.id) } })}
              >
                OK
              </Button>
            </div>
          )}
          <p class="error" role="alert">
            {error}
          </p>
        </div>
      )}
      {/* There before anything is said, so a screen reader hears the change. */}
      <p class="sr-only" role="alert">
        {rings.length > 0 && `${rings.map(aloud).join(" ")} Press Super and P to answer.`}
      </p>
      <p class="sr-only" role="status">
        {missed.length > 0 && `${missed.map((m) => m.text).join(" ")} Press Super and P, then Enter, to close this.`}
      </p>
    </>
  );
}

startMotion();
const root = document.getElementById("root");
if (root) {
  render(<Ringing />, root);
}
