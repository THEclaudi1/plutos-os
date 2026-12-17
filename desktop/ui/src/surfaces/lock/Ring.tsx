// What rings on a locked computer, and what was missed
// (docs/superpowers/specs/2026-12-17-clock-design.md). One at a time: the next one shows when this
// one is answered. It says what it is and when, and never its name, whatever the view carries.
import { Button } from "../../lib/components/Button";
import { LATER, useAnswers } from "../../lib/ringing";
import type { MissedView } from "../../gen/MissedView";
import type { RingView } from "../../gen/RingView";

/** The planet of the Sunrise wallpaper (session/data/wallpapers/sunrise.svg), its top above the
 * lower edge of the screen. It is as big as the screen is high, so it never gets under the words
 * below the password. */
export function Planet() {
  return (
    <svg class="planet" viewBox="0 0 1200 800" preserveAspectRatio="xMidYMax meet" aria-hidden="true" focusable="false">
      <g>
        <circle cx="600" cy="1110" r="540" />
        <path
          transform="translate(600 850) scale(17)"
          d="M0 10C-14 0-14-12-6-12-2-12 0-9 0-7 0-9 2-12 6-12 14-12 14 0 0 10Z"
        />
      </g>
    </svg>
  );
}

/** The password field is native, so the way there from the last button is the host's. */
const leave = (e: KeyboardEvent, back: boolean, toPassword: () => void) => {
  if (e.key !== "Tab" || e.shiftKey !== back) return;
  e.preventDefault();
  toPassword();
};

export function Ring({ ring, toPassword }: { ring: RingView; toPassword: () => void }) {
  const { armed, error, send } = useAnswers(`${ring.id} ${ring.time}`);
  const later = LATER[ring.kind];
  return (
    <div class="ring" data-part="ring">
      <Button
        class="stop"
        busy={!armed}
        onClick={() => send({ call: "ringer_answer", args: { id: ring.id, answer: "stop" } })}
        onKeyDown={(e) => leave(e, true, toPassword)}
      >
        Stop
      </Button>
      <Button
        class="later"
        busy={!armed}
        onClick={() => send({ call: "ringer_answer", args: { id: ring.id, answer: later.answer } })}
        onKeyDown={(e) => leave(e, false, toPassword)}
      >
        {later.words}
      </Button>
      <p class="ring-error" role="alert">
        {error}
      </p>
    </div>
  );
}

/** The newest one, and how many more there are. */
export function Missed({ missed }: { missed: MissedView[] }) {
  const shown = missed.at(-1);
  const { armed, error, send } = useAnswers(String(shown?.id));
  if (!shown) return null;
  return (
    <section class="missed" data-part="missed" aria-label="Missed">
      <p>
        {error ? <span role="alert">{error}</span> : shown.text}
        {missed.length > 1 && <span class="more"> And {missed.length - 1} more.</span>}
      </p>
      <Button busy={!armed} onClick={() => send({ call: "ringer_dismiss", args: { ids: [shown.id] } })}>
        OK
      </Button>
    </section>
  );
}
