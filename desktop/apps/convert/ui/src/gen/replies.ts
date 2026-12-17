// The shapes pikko_convert::ui_backend answers with. Kept by hand.
import type { ConvertStatus } from "./ConvertStatus";

/** `refusals` are Refusal::words(): plain words ending with what to do. */
export type PreflightReply = { ok: boolean; refusals: string[]; snapshots: boolean };

/** One line of /run/pikko/convert-progress; `failed` is set on the last line of a failed run. */
export type Progress = { done: number; total: number; words: string; failed?: boolean };

export type StatusReply = { status: ConvertStatus; progress: Progress | null };
