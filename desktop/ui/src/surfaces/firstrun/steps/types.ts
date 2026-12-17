import type { FirstRunView } from "../../../gen/FirstRunView";

/** What every step gets: the host's view and a way to make a call and see its refusal. */
export type StepProps = {
  view: FirstRunView;
  /** Runs a call; a refusal is said on the screen in words. */
  run(p: Promise<unknown>): void;
};

/** One tabbable choice among several (a radio group): arrows move and pick. */
export function arrowTarget(key: string, i: number, n: number): number | null {
  if (key === "ArrowRight" || key === "ArrowDown") return (i + 1) % n;
  if (key === "ArrowLeft" || key === "ArrowUp") return (i - 1 + n) % n;
  if (key === "Home") return 0;
  if (key === "End") return n - 1;
  return null;
}
