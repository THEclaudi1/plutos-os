// The fixed asks Settings may send through the shell (`dock_canned_ask`),
// and the words each one asks. Mirrors `CannedAsk::text` in
// desktop/syscore/src/canned.rs: the type comes from ts-rs, so a new kind
// there fails to compile here until it has its words, and dock.spec.ts
// (`canned_text_table_matches_rust_enum`) checks every text against Rust.
import type { CannedAsk } from "../../gen/CannedAsk";

export const CANNED_TEXT: Record<CannedAsk, string> = {
  "free-up-space": "Free up space on this computer",
  "set-up-dev-tools": "Set up developer tools",
};

/** The words for `kind`, or null when it isn't in the table (never sent). */
export function cannedText(kind: string): string | null {
  return Object.hasOwn(CANNED_TEXT, kind) ? CANNED_TEXT[kind as CannedAsk] : null;
}
