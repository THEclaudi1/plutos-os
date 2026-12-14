// The editor's types map one-to-one onto the internal format (core/pikko-doc:
// `Deck`, `Slide`, `Run`), so what the person sees is what is saved and
// exported. Theme and layout names are the format's own.
import type { Run } from "../docs/schema";

export type Theme = "Pikko" | "Plain" | "Dark";
export const THEMES: readonly Theme[] = ["Pikko", "Plain", "Dark"];
export const THEME_LABEL: Record<Theme, string> = { Pikko: "Plutos", Plain: "Plain", Dark: "Dark" };

export type Layout = "Title" | "TitleBody" | "TwoColumn" | "Section" | "Picture";
export const LAYOUTS: readonly Layout[] = ["Title", "TitleBody", "TwoColumn", "Section", "Picture"];
export const LAYOUT_LABEL: Record<Layout, string> = {
  Title: "Title",
  TitleBody: "Title and text",
  TwoColumn: "Two columns",
  Section: "Section",
  Picture: "Picture",
};

export interface Slide {
  layout: Layout;
  title: Run[];
  body: Run[][];
  right: Run[][];
  image: string | null;
  notes: string;
}

export interface Deck {
  format_version: number;
  title: string;
  theme: Theme;
  slides: Slide[];
}

/** The format's cap on slides. */
export const MAX_SLIDES = 200;

export const words = (e: unknown): string => (e instanceof Error ? e.message : String(e));

const plain = (text: string): Run => ({
  text,
  bold: false,
  italic: false,
  underline: false,
  font: null,
  size_pt: null,
  color: null,
  link: null,
});

/** The text of a list of runs. */
export const runsText = (runs: Run[]): string => runs.map((r) => r.text).join("");

/**
 * Text typed into a field becomes runs again. A paragraph whose text did not
 * change keeps its runs (and so its bold, italic and links); a changed one
 * becomes one plain run. An empty paragraph has no runs.
 */
export function paragraphsFrom(text: string, before: Run[][]): Run[][] {
  return text.split("\n").map((line, i) => {
    const old = before[i];
    if (old && runsText(old) === line) return old;
    return line === "" ? [] : [plain(line)];
  });
}

export const titleFrom = (text: string, before: Run[]): Run[] =>
  runsText(before) === text ? before : text === "" ? [] : [plain(text)];

export const paragraphsText = (ps: Run[][]): string => ps.map(runsText).join("\n");

export function blankSlide(layout: Layout = "TitleBody"): Slide {
  return { layout, title: [], body: [], right: [], image: null, notes: "" };
}

export const assetUrl = (id: string): string => `pikko://app/slides/asset/${id}`;

/** The colours of a theme (as the exported file uses them). */
export const PALETTE: Record<Theme, { bg: string; ink: string; accent: string }> = {
  Pikko: { bg: "#ffffff", ink: "#16141a", accent: "#8e3b22" },
  Plain: { bg: "#ffffff", ink: "#111111", accent: "#444444" },
  Dark: { bg: "#16141a", ink: "#F4E6D2", accent: "#8ccbea" },
};
