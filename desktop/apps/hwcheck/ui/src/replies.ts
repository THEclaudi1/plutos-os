// The shapes pikko_hwcheck::ui_backend answers with. Kept by hand.

/** The three verdicts, as the backend names them. */
export type VerdictKey = "works" | "works_after_fix" | "wont_work_yet";

/** One part of the computer. `verdict_label` is the plain word shown for the verdict. */
export interface Row {
  part: string;
  label: string;
  verdict: VerdictKey;
  verdict_label: string;
  words: string;
}

/** The reply to `run` and `run_sleep_test`: one row per part (fifteen), in order. */
export interface RunReply {
  rows: Row[];
}

/** The reply to `save_results`: false when the person closed the Save window without choosing. */
export interface SaveReply {
  saved: boolean;
}
