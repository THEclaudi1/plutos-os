// The PAP page <-> host JSON contract (F13): what a web page's provider
// (src/lib/pap) sends its host, and what the host sends it. Written by hand
// from docs/design/pap/pap-v1.proto, whose rules it follows:
//
// - Field names are the proto's in camelCase. Strings go inline (`key`,
//   `roleRaw`, `name`, `description`, `label`), never as string-table refs:
//   the host interns them and fills `new_strings`, which has no twin here.
// - Ids are numbers. The page counts them from 1 and never reuses one, so
//   they stay far below 2^53.
// - `role` is AccessKit's Role variant name, verbatim ("Button").
// - The page numbers its own frames from 1 in `seq` (F12); the host maps them
//   to surface seqs, sets base seqs and translates `resultSeq`.
// - A frame is at most MAX_PART_BYTES as JSON (UTF-8) and holds at most
//   MAX_PART_NODES nodes. A text value over LONG_VALUE_BYTES (as JSON) goes
//   empty ("") on its node and follows as text_delta frames, inside the
//   snapshot's part sequence, before its `more: false` part.
// - Text offsets (text_delta, text info) count Unicode code points, never
//   UTF-16 units (text.ts converts at the DOM boundary).
//
// tests/pap-provider.spec.ts checks every interface here against the proto's
// field set, and the tables against the proto's enums and pap-schema.

/** No frame is larger than this as JSON, in UTF-8 bytes. */
export const MAX_PART_BYTES = 64 * 1024;
/** No frame holds more nodes than this. */
export const MAX_PART_NODES = 2_000;
/** A text value longer than this as JSON (bytes) is sent as text deltas. */
export const LONG_VALUE_BYTES = 32 * 1024;

/** The bits of `PapPageNode.states` (bit n is 1 << n). */
export const STATE = {
  ENABLED: 1 << 0,
  FOCUSED: 1 << 1,
  SELECTED: 1 << 2,
  CHECKED: 1 << 3,
  EXPANDED: 1 << 4,
  BUSY: 1 << 5,
  OFFSCREEN: 1 << 6,
  SECURE: 1 << 7,
  REQUIRED: 1 << 8,
  INVALID: 1 << 9,
  /** The helper's alone, on a window it hides whole: a page never sets it,
   * and the helper clears it in anything a provider sends. */
  HIDDEN: 1 << 10,
} as const;

/** The standard verbs' fixed action indices. */
export const STANDARD_VERBS = {
  press: 1,
  focus: 2,
  set_value: 3,
  select: 4,
  expand: 5,
  collapse: 6,
  scroll_into_view: 7,
  scroll_by: 8,
  context_menu: 9,
} as const;
export type StandardVerb = keyof typeof STANDARD_VERBS;
/** A page's app verbs take indices from here up, never reused. */
export const FIRST_APP_VERB = 100;

/** AccessKit's role names (accesskit 0.25) with PAP's numbers, in the
 * proto's order. `Desktop` is the helper's merged root; a page never sends
 * it. */
export const ROLES = {
  Unknown: 0,
  TextRun: 1,
  Cell: 2,
  Label: 3,
  Image: 4,
  Link: 5,
  Row: 6,
  ListItem: 7,
  ListMarker: 8,
  TreeItem: 9,
  ListBoxOption: 10,
  MenuItem: 11,
  MenuListOption: 12,
  Paragraph: 13,
  GenericContainer: 14,
  CheckBox: 15,
  RadioButton: 16,
  TextInput: 17,
  Button: 18,
  DefaultButton: 19,
  Pane: 20,
  RowHeader: 21,
  ColumnHeader: 22,
  RowGroup: 23,
  List: 24,
  Table: 25,
  LayoutTableCell: 26,
  LayoutTableRow: 27,
  LayoutTable: 28,
  Switch: 29,
  Menu: 30,
  MultilineTextInput: 31,
  SearchInput: 32,
  DateInput: 33,
  DateTimeInput: 34,
  WeekInput: 35,
  MonthInput: 36,
  TimeInput: 37,
  EmailInput: 38,
  NumberInput: 39,
  PasswordInput: 40,
  PhoneNumberInput: 41,
  UrlInput: 42,
  Abbr: 43,
  Alert: 44,
  AlertDialog: 45,
  Application: 46,
  Article: 47,
  Audio: 48,
  Banner: 49,
  Blockquote: 50,
  Canvas: 51,
  Caption: 52,
  Caret: 53,
  Code: 54,
  ColorWell: 55,
  ComboBox: 56,
  EditableComboBox: 57,
  Complementary: 58,
  Comment: 59,
  ContentDeletion: 60,
  ContentInsertion: 61,
  ContentInfo: 62,
  Definition: 63,
  DescriptionList: 64,
  Details: 65,
  Dialog: 66,
  DisclosureTriangle: 67,
  Document: 68,
  EmbeddedObject: 69,
  Emphasis: 70,
  Feed: 71,
  FigureCaption: 72,
  Figure: 73,
  Footer: 74,
  Form: 75,
  Grid: 76,
  GridCell: 77,
  Group: 78,
  Header: 79,
  Heading: 80,
  Iframe: 81,
  IframePresentational: 82,
  ImeCandidate: 83,
  Keyboard: 84,
  Legend: 85,
  LineBreak: 86,
  ListBox: 87,
  Log: 88,
  Main: 89,
  Mark: 90,
  Marquee: 91,
  Math: 92,
  MenuBar: 93,
  MenuItemCheckBox: 94,
  MenuItemRadio: 95,
  MenuListPopup: 96,
  Meter: 97,
  Navigation: 98,
  Note: 99,
  PluginObject: 100,
  ProgressIndicator: 101,
  RadioGroup: 102,
  Region: 103,
  RootWebArea: 104,
  Ruby: 105,
  RubyAnnotation: 106,
  ScrollBar: 107,
  ScrollView: 108,
  Search: 109,
  Section: 110,
  SectionFooter: 111,
  SectionHeader: 112,
  Slider: 113,
  SpinButton: 114,
  Splitter: 115,
  Status: 116,
  Strong: 117,
  Suggestion: 118,
  SvgRoot: 119,
  Tab: 120,
  TabList: 121,
  TabPanel: 122,
  Term: 123,
  Time: 124,
  Timer: 125,
  TitleBar: 126,
  Toolbar: 127,
  Tooltip: 128,
  Tree: 129,
  TreeGrid: 130,
  Video: 131,
  WebView: 132,
  Window: 133,
  PdfActionableHighlight: 134,
  PdfRoot: 135,
  GraphicsDocument: 136,
  GraphicsObject: 137,
  GraphicsSymbol: 138,
  DocAbstract: 139,
  DocAcknowledgements: 140,
  DocAfterword: 141,
  DocAppendix: 142,
  DocBackLink: 143,
  DocBiblioEntry: 144,
  DocBibliography: 145,
  DocBiblioRef: 146,
  DocChapter: 147,
  DocColophon: 148,
  DocConclusion: 149,
  DocCover: 150,
  DocCredit: 151,
  DocCredits: 152,
  DocDedication: 153,
  DocEndnote: 154,
  DocEndnotes: 155,
  DocEpigraph: 156,
  DocEpilogue: 157,
  DocErrata: 158,
  DocExample: 159,
  DocFootnote: 160,
  DocForeword: 161,
  DocGlossary: 162,
  DocGlossRef: 163,
  DocIndex: 164,
  DocIntroduction: 165,
  DocNoteRef: 166,
  DocNotice: 167,
  DocPageBreak: 168,
  DocPageFooter: 169,
  DocPageHeader: 170,
  DocPageList: 171,
  DocPart: 172,
  DocPreface: 173,
  DocPrologue: 174,
  DocPullquote: 175,
  DocQna: 176,
  DocSubtitle: 177,
  DocTip: 178,
  DocToc: 179,
  ListGrid: 180,
  Terminal: 181,
  Desktop: 1000,
} as const;
export type PapRole = keyof typeof ROLES;

export const PARAM_KINDS = ["string", "number", "boolean", "one_of", "file_token"] as const;
export type ParamKind = (typeof PARAM_KINDS)[number];
export const RISKS = ["read", "change", "send", "delete", "spend"] as const;
export type Risk = (typeof RISKS)[number];
export const UNDO_KINDS = ["app", "files", "none"] as const;
export type UndoKind = (typeof UNDO_KINDS)[number];
export const INVOKE_STATUSES = ["done", "refused", "failed"] as const;
export type InvokeStatus = (typeof INVOKE_STATUSES)[number];
export const RELATION_KINDS = ["labelled_by", "controls", "error_message"] as const;
export type RelationKind = (typeof RELATION_KINDS)[number];

// ---------------------------------------------------------------------------
// The tree
// ---------------------------------------------------------------------------

/** A node's value: text or a number, at most one set. `{}` (in a diff) means
 * the node has no value now. Never sent on a node with STATE.SECURE. */
export interface PapValueJson {
  text?: string;
  number?: number;
}

/** Surface pixels (CSS px x devicePixelRatio), relative to the surface's
 * top-left corner; x and y may be negative, w and h never are. */
export interface PapRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface PapRelationJson {
  kind: RelationKind;
  targets: number[];
}

/** Caret and selection of a text value, in code points; sent whole when any
 * of it changes. `{}` means no caret now. */
export interface PapTextInfoJson {
  caret?: number;
  selectionStart?: number;
  selectionEnd?: number;
  lineStarts?: number[];
}

/** One node. In a snapshot it has every field that is not at its default;
 * in a diff it is an upsert: the id plus only the fields that changed (a
 * field back at its default is sent as "", 0, [] or {}). */
export interface PapPageNode {
  id: number;
  key?: string;
  role?: PapRole;
  roleRaw?: string;
  name?: string;
  description?: string;
  value?: PapValueJson;
  states?: number;
  bounds?: PapRect;
  children?: number[];
  /** Action indices: STANDARD_VERBS (1-9), app verbs FIRST_APP_VERB and up. */
  actions?: number[];
  relations?: PapRelationJson[];
  text?: PapTextInfoJson;
  /** On a list, grid or table sent viewport-only: the total row count, of
   * which only the visible rows are children. Also set to the original child
   * count when a children list too long for a frame is cut. */
  rowCount?: number;
}

// ---------------------------------------------------------------------------
// Actions
// ---------------------------------------------------------------------------

export interface ParamSpecJson {
  name: string;
  kind: ParamKind;
  /** For "one_of" only. */
  choices?: string[];
}

export interface ActionDescriptorJson {
  index: number;
  id: string;
  label: string;
  params: ParamSpecJson[];
  risk: Risk;
  undo: UndoKind;
  shortcut?: string;
}

// ---------------------------------------------------------------------------
// Frames (page -> host)
// ---------------------------------------------------------------------------

interface PapFrameBase {
  /** The page's own frame number, from 1. */
  seq: number;
}

export interface PapSnapshotFrame extends PapFrameBase {
  kind: "snapshot";
  root: number;
  nodes: PapPageNode[];
  /** On the last part: the focused node, absent or 0 when none. */
  focus?: number;
  actions?: ActionDescriptorJson[];
  /** true on every part but the last. */
  more: boolean;
  documents?: string[];
}

/** One change. A change too big for one frame is sent as consecutive diff
 * frames with `more: true` on all but the last; the host applies them as one
 * change (it may hold orphans, or a node under two parents, in between). */
export interface PapDiffFrame extends PapFrameBase {
  kind: "diff";
  upserts: PapPageNode[];
  /** Removed nodes; removing one removes its subtree. */
  removed: number[];
  /** Present when focus moved; 0 when nothing has focus now. */
  focus?: number;
  actions?: ActionDescriptorJson[];
  /** More diff frames of this same change follow. */
  more: boolean;
}

/** Delete `deleteLen` code points at `start`, then insert `insert` there. */
export interface PapTextDeltaFrame extends PapFrameBase {
  kind: "text_delta";
  node: number;
  start: number;
  deleteLen: number;
  insert: string;
}

export interface PapSettleFrame extends PapFrameBase {
  kind: "settle";
  busy: boolean;
}

export interface PapActivatedFrame extends PapFrameBase {
  kind: "activated";
  node: number;
  byUser: boolean;
}

export type PapPageFrame = PapSnapshotFrame | PapDiffFrame | PapTextDeltaFrame | PapSettleFrame | PapActivatedFrame;

// ---------------------------------------------------------------------------
// Invokes (host -> page) and their results (page -> host)
// ---------------------------------------------------------------------------

/** A u64 as a decimal string, the proto3 JSON form of uint64: a JS number
 * would round past 2^53 without a word, a string can't. */
export type U64String = string;

export interface PapPageInvoke {
  /** Unique for the page's lifetime. The page remembers an id until its
   * deadline has passed: a repeat before then gets the first invoke's reply
   * (the action runs once); after it the id is forgotten, so a repeat with
   * the old deadline is refused "late". */
  requestId: number;
  /** Absent for an app verb called without a node. */
  node?: number;
  /** The action's index in this page's own space. */
  action: number;
  params: Record<string, string | number | boolean>;
  /** The change (a UUID in text form) the action belongs to, if any. */
  changeId?: string;
  /** Wall-clock Unix ms (u64) after which the page must not start the
   * action; see isLate. */
  deadlineUnixMs: U64String;
}

export interface PapPageResult {
  /** The invoke's requestId; 0 for a malformed invoke that carried no
   * readable one (answered `refused`, "Bad invoke."). */
  requestId: number;
  status: InvokeStatus;
  /** The page's own seq of the frame that shows the result; 0 when nothing
   * changed. The host translates it. */
  resultSeq: number;
  /** For undo "app": a token of at most 256 bytes (UTF-8). */
  undoToken?: string;
  /** Why it was refused or failed; "late" for a late invoke. */
  message?: string;
}

const U64_MAX = (1n << 64n) - 1n;

/** True when an invoke with this deadline must not start at `nowMs`: the
 * deadline has passed, or it is not a u64 in decimal (fail closed). A late
 * invoke is answered `{ status: "refused", message: "late" }` and never
 * runs. */
export function isLate(deadlineUnixMs: U64String, nowMs: number = Date.now()): boolean {
  if (!/^\d{1,20}$/.test(deadlineUnixMs)) return true;
  const deadline = BigInt(deadlineUnixMs);
  if (deadline > U64_MAX) return true;
  return BigInt(Math.floor(nowMs)) > deadline;
}
