// What the card on the desktop and the lock screen share about things that ring.
import type { RingAnswer } from "../gen/RingAnswer";
import type { RingKind } from "../gen/RingKind";

/** A button counts this long after what rings came or changed, so a click meant for what was there
 * before doesn't stop an alarm. */
export const ARM_MS = 600;

/** The button beside Stop. */
export const LATER: Record<RingKind, { words: string; answer: RingAnswer }> = {
  alarm: { words: "Snooze 10 minutes", answer: "snooze" },
  timer: { words: "Add a minute", answer: "add_minute" },
};
