// Mirrors pikko_convert::status::ConvertStatus and the types it holds
// (pikko_os_core::JournalState, RemovalOffer). Kept by hand.
export type JournalState = "Applying" | "Applied" | "Undoing" | "Undone" | "GnomeRemoved";

export type RemovalOffer = { size_mb: number; words: string };

/** `Undone` with `can_undo` false also means "nothing was ever switched". */
export type ConvertStatus = {
  state: JournalState;
  can_undo: boolean;
  removal_offer: RemovalOffer | null;
  snapshot: string | null;
};
