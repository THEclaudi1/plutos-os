// The Notes app (board: AppNotes): a list of notes with the pinned ones first,
// an editor, checklist items drawn with check boxes, and Summarise. No
// folders, sharing or "Ask Notes" (ruling 6).
//
// The page keeps nothing. Typing sends a draft to the host (at most one every
// 300 ms); the host writes the note file after 2 s without another, says so
// with a `saved` event, and only then does the footer say "Saved on this
// device". Leaving the field, pinning, switching notes and every other action
// that would lose the draft commit it first. A click on a check box is
// `notes_toggle_item`: the host flips the line and answers with the note.
// Everything the host or a note says is shown as text, never as markup.
import { useEffect, useRef, useState } from "preact/hooks";
import type { NotesEvent } from "../../gen/apps/NotesEvent";
import type { NotesListReply } from "../../gen/apps/NotesListReply";
import type { NoteRow } from "../../gen/apps/NoteRow";
import type { NotesSummary } from "../../gen/apps/NotesSummary";
import type { NoteView } from "../../gen/apps/NoteView";
import type { Recovered } from "../../gen/apps/Recovered";
import { appCall, onAppMenu, onHostEvent } from "../../lib/appbridge";
import { WHERE_TAG } from "../../lib/components/Card";
import { type AppApi, startApp } from "../_shell";
import "./notes.css";

/** The most drafts the page sends: one per this many milliseconds. */
export const DRAFT_EVERY_MS = 300;
/** How long Undo is offered after a delete. */
export const UNDO_MS = 10_000;
/** The bridge takes 64 KB a call, JSON-escaped; a note typed here stays well inside. */
export const MAX_NOTE_BYTES = 30_000;

const TOO_LONG = "This note is as long as Notes can hold for now.";

function report(what: string, e: unknown): void {
  console.log(`notes: ${what} failed: ${e instanceof Error ? e.message : String(e)}`);
}

const words = (e: unknown): string => (e instanceof Error ? e.message : String(e));

/** The first non-blank line, trimmed, at most 80 characters (the host's rule). */
export function titleOf(body: string): string {
  const line = body
    .split("\n")
    .map((l) => l.trim())
    .find((l) => l !== "");
  return [...(line ?? "")].slice(0, 80).join("");
}

export interface Item {
  line: number;
  done: boolean;
  text: string;
}

/** The check-box lines of a note ("- [ ] text" and "- [x] text"). */
export function itemsOf(body: string): Item[] {
  const out: Item[] = [];
  body.split("\n").forEach((l, line) => {
    const m = /^\s*- \[( |x|X)\] (.*)$/.exec(l);
    if (m) out.push({ line, done: m[1] !== " ", text: (m[2] ?? "").trimEnd() });
  });
  return out;
}

const two = (n: number): string => String(n).padStart(2, "0");

/** Unix seconds as the person's clock reads them. */
function clock(at: number): string {
  const d = new Date(at * 1000);
  return `${two(d.getHours())}:${two(d.getMinutes())}`;
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** A list row's time: the time today, the date otherwise. */
function when(at: number): string {
  const d = new Date(at * 1000);
  const now = new Date();
  const today = d.getFullYear() === now.getFullYear() && d.getMonth() === now.getMonth() && d.getDate() === now.getDate();
  return today ? clock(at) : `${d.getDate()} ${MONTHS[d.getMonth()]}`;
}

type Open = { kind: "note"; id: string } | { kind: "backup"; id: string; title: string; text: string } | null;

function Notes({ boot, app }: { boot: Boot; app: AppApi }) {
  const [rows, setRows] = useState<NoteRow[]>(boot.list.notes);
  const [recovered, setRecovered] = useState<Recovered[]>(boot.list.recovered);
  const [bannerShown, setBannerShown] = useState(boot.list.recovered.length > 0);
  const [open, setOpen] = useState<Open>(null);
  const [text, setTextState] = useState("");
  const [pinned, setPinned] = useState(false);
  /** Unix seconds of the last commit of the open note; null: typed since. */
  const [savedAt, setSavedAt] = useState<number | null>(null);
  const [search, setSearch] = useState("");
  const [summary, setSummary] = useState<NotesSummary | null>(null);
  const [summarising, setSummarising] = useState(false);
  // True while the one-time "send this note to the cloud?" notice is open.
  const [consent, setConsent] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [undo, setUndo] = useState<{ id: string } | null>(null);

  // What the handlers below must see now, not as of the render that made them.
  const cur = useRef({ id: null as string | null, text: "", pinned: false, dirty: false });
  const draft = useRef({ lastSent: -Infinity, timer: undefined as number | undefined, unsent: false });
  const undoTimer = useRef<number | undefined>(undefined);
  const field = useRef<HTMLTextAreaElement>(null);
  const focusField = useRef(false);

  useEffect(() => {
    if (focusField.current) {
      focusField.current = false;
      field.current?.focus();
    }
  });

  const setText = (t: string) => {
    cur.current.text = t;
    setTextState(t);
  };

  // ---- drafts -------------------------------------------------------------

  const sendDraft = () => {
    const d = draft.current;
    window.clearTimeout(d.timer);
    d.timer = undefined;
    d.unsent = false;
    d.lastSent = Date.now();
    const id = cur.current.id;
    if (id === null) return;
    appCall({ call: "notes_draft", args: { id, body: cur.current.text } }).catch((e: unknown) => {
      report("notes_draft", e);
      setError(words(e));
    });
  };

  const queueDraft = () => {
    const d = draft.current;
    d.unsent = true;
    const wait = d.lastSent + DRAFT_EVERY_MS - Date.now();
    if (wait <= 0) sendDraft();
    else d.timer ??= window.setTimeout(sendDraft, wait);
  };

  /** The host has the text as typed so far (before anything that needs it). */
  const flushDraft = () => {
    if (draft.current.unsent) sendDraft();
  };

  /** Commits the open note now, when something was typed. */
  const commit = async () => {
    const c = cur.current;
    if (c.id === null || !c.dirty) return;
    window.clearTimeout(draft.current.timer);
    draft.current.timer = undefined;
    draft.current.unsent = false;
    try {
      const v = (await appCall({
        call: "notes_save",
        args: { id: c.id, body: c.text, pinned: c.pinned },
      })) as NoteView;
      if (cur.current.id === v.id && cur.current.text === v.body) {
        cur.current.dirty = false;
        setSavedAt(v.updated);
      }
    } catch (e) {
      report("notes_save", e);
      setError(words(e));
    }
  };

  // ---- the list -------------------------------------------------------------

  const refresh = async (): Promise<NoteRow[]> => {
    try {
      const l = (await appCall({ call: "notes_list" })) as NotesListReply;
      setRows(l.notes);
      return l.notes;
    } catch (e) {
      report("notes_list", e);
      setError(words(e));
      return [];
    }
  };

  const show = (v: NoteView) => {
    cur.current = { id: v.id, text: v.body, pinned: v.pinned, dirty: false };
    setOpen({ kind: "note", id: v.id });
    setTextState(v.body);
    setPinned(v.pinned);
    setSavedAt(v.updated);
    setSummary(null);
    setError(null);
    app.saveState(JSON.stringify({ id: v.id }));
  };

  const choose = async (id: string) => {
    flushDraft();
    await commit();
    try {
      show((await appCall({ call: "notes_get", args: { id } })) as NoteView);
    } catch (e) {
      setError(words(e));
      void refresh();
    }
  };

  const chooseBackup = async (r: Recovered) => {
    flushDraft();
    await commit();
    try {
      const v = (await appCall({ call: "notes_get", args: { id: r.id } })) as NoteView;
      cur.current = { id: null, text: "", pinned: false, dirty: false };
      setOpen({ kind: "backup", id: r.id, title: r.earlier_title, text: v.backup ?? "" });
      setSummary(null);
      setError(null);
    } catch (e) {
      setError(words(e));
    }
  };

  const clear = () => {
    cur.current = { id: null, text: "", pinned: false, dirty: false };
    setOpen(null);
    setTextState("");
    setSummary(null);
  };

  const newNote = async () => {
    flushDraft();
    await commit();
    try {
      const v = (await appCall({ call: "notes_new" })) as NoteView;
      focusField.current = true;
      show(v);
      await refresh();
    } catch (e) {
      setError(words(e));
    }
  };

  const deleteNote = async () => {
    const id = cur.current.id;
    if (id === null) return;
    flushDraft();
    try {
      await appCall({ call: "notes_delete", args: { id } });
    } catch (e) {
      setError(words(e));
      return;
    }
    clear();
    window.clearTimeout(undoTimer.current);
    setUndo({ id });
    undoTimer.current = window.setTimeout(() => setUndo(null), UNDO_MS);
    const left = await refresh();
    if (left[0]) await choose(left[0].id);
  };

  const undoDelete = async () => {
    if (!undo) return;
    window.clearTimeout(undoTimer.current);
    const id = undo.id;
    setUndo(null);
    try {
      await appCall({ call: "notes_restore", args: { id } });
      await refresh();
      await choose(id);
    } catch (e) {
      setError(words(e));
    }
  };

  const togglePin = async () => {
    const c = cur.current;
    if (c.id === null) return;
    flushDraft();
    const next = !c.pinned;
    try {
      const v = (await appCall({ call: "notes_save", args: { id: c.id, body: c.text, pinned: next } })) as NoteView;
      c.pinned = v.pinned;
      c.dirty = false;
      setPinned(v.pinned);
      setSavedAt(v.updated);
      await refresh();
    } catch (e) {
      setError(words(e));
    }
  };

  const toggleItem = async (line: number) => {
    const id = cur.current.id;
    if (id === null) return;
    flushDraft();
    try {
      const v = (await appCall({ call: "notes_toggle_item", args: { id, line } })) as NoteView;
      if (cur.current.id !== id) return;
      cur.current.dirty = false;
      setText(v.body);
      setSavedAt(v.updated);
    } catch (e) {
      setError(words(e));
    }
  };

  const summarise = async () => {
    const id = cur.current.id;
    if (id === null || summarising) return;
    flushDraft();
    setSummarising(true);
    setSummary(null);
    try {
      const s = (await appCall({ call: "notes_summarise", args: { id } })) as NotesSummary;
      if (s.kind === "needs_consent") {
        // Nothing was sent. Ask first; the answer is saved in Settings > AI.
        if (cur.current.id === id) setConsent(true);
      } else if (cur.current.id === id) {
        setSummary(s);
      }
    } catch (e) {
      if (cur.current.id === id) setSummary({ kind: "down", message: words(e) });
    } finally {
      setSummarising(false);
    }
  };

  const answerConsent = async (choice: "allow" | "never") => {
    setConsent(false);
    try {
      await appCall({ call: "notes_cloud_choice", args: { choice } });
    } catch (e) {
      setSummary({ kind: "down", message: words(e) });
      return;
    }
    // "Never" still summarises, on this device; "Allow" sends the note.
    void summarise();
  };

  const onType = (value: string, el: HTMLTextAreaElement) => {
    if (new TextEncoder().encode(value).length > MAX_NOTE_BYTES) {
      el.value = cur.current.text;
      setError(TOO_LONG);
      return;
    }
    setError(null);
    cur.current.dirty = true;
    setText(value);
    setSavedAt(null);
    queueDraft();
  };

  // ---- the host's events, keys and first note ---------------------------------

  useEffect(
    () =>
      onHostEvent((e) => {
        const ev = e as NotesEvent;
        if (ev.event !== "saved") return;
        // Saved is what was sent: text typed since is not.
        if (cur.current.id === ev.data.id && !draft.current.unsent) {
          cur.current.dirty = false;
          setSavedAt(ev.data.at);
          void refresh();
        }
      }),
    [],
  );

  // The menu bar's items: the buttons' own actions, and the editor's edit
  // commands (as the keys give them) on the note's text.
  const onMenu = (item: string) => {
    const editor = (command: "undo" | "cut" | "copy" | "paste") => {
      const el = field.current;
      if (!el) return;
      el.focus();
      document.execCommand(command);
    };
    // What the buttons are drawn for: a note open for writing (not an
    // earlier version, read only).
    const writing = open?.kind === "note";
    if (item !== "file.new_note" && !writing) return;
    switch (item) {
      case "file.new_note":
        void newNote();
        break;
      case "file.delete_note":
        void deleteNote();
        break;
      case "edit.undo":
        editor("undo");
        break;
      case "edit.cut":
        editor("cut");
        break;
      case "edit.copy":
        editor("copy");
        break;
      case "edit.paste":
        editor("paste");
        break;
      case "note.pin":
        void togglePin();
        break;
      case "note.summarise":
        // The same press as the Summarise button: the only way the note's
        // text goes anywhere, and only because it was asked for.
        void summarise();
        break;
    }
  };
  const menuRef = useRef(onMenu);
  menuRef.current = onMenu;
  useEffect(() => onAppMenu((item) => menuRef.current(item)), []);

  useEffect(() => {
    const onKey = (ev: KeyboardEvent) => {
      if (!ev.ctrlKey || ev.altKey || ev.shiftKey) return;
      if (ev.key === "n") {
        ev.preventDefault();
        void newNote();
      } else if (ev.key === "f") {
        ev.preventDefault();
        document.getElementById("notes-search")?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    // What recovery kept is shown first; else where the person was; else the top.
    const first = boot.list.recovered[0]?.id ?? boot.restoredId ?? boot.list.notes[0]?.id;
    if (first && boot.list.notes.some((n) => n.id === first)) void choose(first);
    return () => {
      window.clearTimeout(draft.current.timer);
      window.clearTimeout(undoTimer.current);
    };
  }, []);

  // ---- drawing ------------------------------------------------------------------

  const q = search.trim().toLowerCase();
  const shown = rows
    .map((r) => (open?.kind === "note" && r.id === open.id ? { ...r, title: titleOf(text), pinned } : r))
    .filter((r) => q === "" || r.title.toLowerCase().includes(q));
  const items = open?.kind === "note" ? itemsOf(text) : [];
  const backups = recovered.filter((r) => r.has_backup);
  const kept = backups[0];

  return (
    <main class="notes">
      <aside class="rail" aria-label="Your notes">
        <div class="rail-head">
          <h1>Notes</h1>
          <button type="button" class="primary" onClick={() => void newNote()}>
            New note
          </button>
        </div>
        <input
          id="notes-search"
          class="search"
          type="search"
          aria-label="Search notes"
          placeholder="Search titles"
          autocomplete="off"
          value={search}
          onInput={(e) => setSearch(e.currentTarget.value)}
        />
        <ul class="list" aria-label="Notes">
          {shown.map((r) => (
            <li key={r.id}>
              <button
                type="button"
                class="row"
                data-title={r.title}
                aria-current={open?.kind === "note" && open.id === r.id ? "true" : undefined}
                onClick={() => void choose(r.id)}
              >
                <span class="row-title" dir="auto">
                  {r.title === "" ? "Empty note" : r.title}
                </span>
                <span class="row-meta">
                  {r.pinned ? (
                    <>
                      <span class="pin" aria-hidden="true">
                        ●
                      </span>
                      <span class="sr">Pinned</span>
                    </>
                  ) : null}
                  <span data-time>{when(r.updated)}</span>
                </span>
              </button>
            </li>
          ))}
          {q === "" &&
            backups.map((r) => (
              <li key={`b-${r.id}`}>
                <button
                  type="button"
                  class="row backup"
                  aria-current={open?.kind === "backup" && open.id === r.id ? "true" : undefined}
                  onClick={() => void chooseBackup(r)}
                >
                  <span class="row-title" dir="auto">
                    {`${r.earlier_title === "" ? "Empty note" : r.earlier_title} (before recovery)`}
                  </span>
                  <span class="row-meta">Read only</span>
                </button>
              </li>
            ))}
        </ul>
        {shown.length === 0 && q !== "" ? <p class="none">No notes match.</p> : null}
        {rows.length === 0 && q === "" ? <p class="none">No notes yet.</p> : null}
      </aside>

      <section class="editor" aria-label="Editor">
        {bannerShown && recovered.length > 0 ? (
          <div class="banner">
            <span id="rec-label" class="sr">
              Recovery
            </span>
            <p id="rec-text" role="status" aria-labelledby="rec-label rec-text">
              {kept
                ? `I kept your unsaved text. The earlier version is in ${kept.earlier_title === "" ? "Empty note" : kept.earlier_title} (before recovery).`
                : "I kept your unsaved text."}
            </p>
            <button type="button" class="quiet" onClick={() => setBannerShown(false)}>
              Dismiss
            </button>
          </div>
        ) : null}

        {open === null ? (
          <p class="empty">Choose a note, or start a new one.</p>
        ) : open.kind === "backup" ? (
          <>
            <textarea
              class="body"
              aria-label="Earlier version, read only"
              readOnly
              value={open.text}
              dir="auto"
            />
            <p class="foot" data-part="footer">
              The text before the recovery. It can't be changed here.
            </p>
          </>
        ) : (
          <>
            <div class="bar" role="toolbar" aria-label="Note actions">
              <button type="button" class="quiet" aria-pressed={pinned} onClick={() => void togglePin()}>
                {pinned ? "Unpin note" : "Pin note"}
              </button>
              <button type="button" class="quiet" aria-busy={summarising} onClick={() => void summarise()}>
                Summarise
              </button>
              <button type="button" class="quiet danger" onClick={() => void deleteNote()}>
                Delete note
              </button>
            </div>
            {consent ? (
              <section class="summary consent" role="alertdialog" aria-labelledby="consent-title" aria-describedby="consent-text">
                <p id="consent-title">
                  <strong>Send this note to the cloud?</strong>
                </p>
                <p id="consent-text">
                  To summarise a note in the cloud, the text of the note is sent over the internet to OpenRouter, which passes it
                  to the AI company that runs the model (set in Settings {"›"} AI), chosen so that it does not keep or train on it.
                  Nothing is sent until you choose. You can change this any time in Settings {"›"} AI.
                </p>
                <div class="bar">
                  <button type="button" class="quiet" onClick={() => void answerConsent("allow")}>
                    Allow
                  </button>
                  <button type="button" class="quiet" onClick={() => void answerConsent("never")}>
                    Never send notes
                  </button>
                  <button type="button" class="quiet" onClick={() => setConsent(false)}>
                    Not now
                  </button>
                </div>
              </section>
            ) : null}
            <textarea
              ref={field}
              class="body"
              aria-label="Note"
              spellcheck={false}
              value={text}
              dir="auto"
              onInput={(e) => onType(e.currentTarget.value, e.currentTarget)}
              onBlur={() => {
                flushDraft();
                void commit();
              }}
            />
            {items.length > 0 ? (
              <ul class="checks" aria-label="Checklist">
                {items.map((it) => (
                  <li key={it.line}>
                    <label>
                      <input type="checkbox" checked={it.done} onChange={() => void toggleItem(it.line)} />
                      <span class={it.done ? "done" : undefined} dir="auto">
                        {it.text}
                      </span>
                    </label>
                  </li>
                ))}
              </ul>
            ) : null}
            {summary !== null && summary.kind !== "needs_consent" ? (
              // Named by its own words (aria-labelledby), so a screen reader and
              // the rig's AT-SPI tree read the summary, not only "Summary".
              <section class="summary" aria-labelledby="sum-label sum-tag sum-text" aria-live="polite">
                <span id="sum-label" class="sr">
                  Summary
                </span>
                {summary.kind === "done" && summary.place ? (
                  <span id="sum-tag" class={`where ${summary.place}`}>
                    {summary.place === "cloud" ? "Sent to the cloud" : WHERE_TAG[summary.place]}
                  </span>
                ) : null}
                <p id="sum-text" dir="auto">
                  {summary.message}
                </p>
              </section>
            ) : null}
            {/* Named by its own words too (a plain aria-label would hide them from the AT-SPI tree). */}
            <span id="foot-label" class="sr">
              Save state
            </span>
            <p id="foot-text" class="foot" role="status" aria-labelledby="foot-label foot-text" data-part="footer">
              {savedAt === null ? (
                "Not saved yet"
              ) : (
                <>
                  Saved on this device · <span data-time>{clock(savedAt)}</span>
                </>
              )}
            </p>
          </>
        )}
        {error !== null ? (
          <p class="error" role="alert">
            {error}
          </p>
        ) : null}
      </section>

      {undo !== null ? (
        <div class="toast" role="status" aria-label="Deleted">
          <span>Note deleted</span>
          <button type="button" class="quiet" onClick={() => void undoDelete()}>
            Undo
          </button>
        </div>
      ) : null}
    </main>
  );
}

interface Boot {
  list: NotesListReply;
  restoredId: string | null;
}

/** Waits for the list (and what start-up recovery kept), then draws Notes. */
function Start({ app }: { app: AppApi }) {
  const [boot, setBoot] = useState<Boot | null>(null);
  useEffect(() => {
    appCall({ call: "notes_list" }).then(
      (l) => {
        let restoredId: string | null = null;
        try {
          const s = JSON.parse(app.restored ?? "null") as { id?: unknown } | null;
          restoredId = typeof s?.id === "string" ? s.id : null;
        } catch {
          restoredId = null;
        }
        setBoot({ list: l as NotesListReply, restoredId });
      },
      (e: unknown) => report("notes_list", e),
    );
  }, []);
  return boot ? <Notes boot={boot} app={app} /> : null;
}

startApp((app) => <Start app={app} />);
