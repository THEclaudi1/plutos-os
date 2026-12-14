// What the Camera's host says. File names are the person's own folders' names, drawn as text
// nodes. Nothing here is sent anywhere.
import type { CamMode } from "../../gen/apps/CamMode";

export type { CamMode };

export type StateKind = "ready" | "recording" | "lost" | "error";

export interface CamState {
  kind: StateKind;
  text: string;
}

export const MODES: { id: CamMode; label: string }[] = [
  { id: "photo", label: "Photo" },
  { id: "video", label: "Video" },
  { id: "scan", label: "Scan" },
  { id: "call", label: "Check before a call" },
];

export const words = (e: unknown): string => (e instanceof Error ? e.message : String(e));
