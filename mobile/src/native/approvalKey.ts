// The approval key: a hardware-backed signing key that proves a person was at
// the phone when they answered. Only the types are here for now; the native
// implementation arrives with the approval work.
export type ApprovalError = "cancelled" | "invalidated" | "unavailable";

export interface ApprovalKey {
  /** Base64 of the 65-byte public point; replaces any old key. */
  create(): Promise<string>;
  sign(message: string, reason: string): Promise<{ ok: true; sig: string } | { ok: false; error: ApprovalError }>;
  remove(): Promise<void>;
}
