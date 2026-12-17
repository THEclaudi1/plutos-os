// The Apps grid (board: Apps, design 9.2.8), a panel opened by the dock's All
// apps button or the command bar's "Apps". Esc closes it (the host sees Esc
// first and closes it from anywhere).
// - Sections: "Built in" (the apps Pikko ships), "Made by you" and "From the
//   web" (only when they have apps: agentd phase 2). An empty section is not
//   drawn at all.
// - Each app is a tile: Open (the tile itself) starts it and the grid closes;
//   the pin switch ("Pin {name} to the dock") writes the dock's pinned apps;
//   Remove (made and web apps only, never built-in ones) asks first.
// - "Describe an app to make": until phase 2 it answers on this page, "Making
//   apps isn't ready yet. It's coming in a later update.", and sends nothing
//   anywhere (there is no call for it).
// - "Get more apps" shows only when the App Store is installed.
// - The arrow keys move between tiles.
// App names are outside text: text nodes only.
import { render } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import "../../lib/base.css";
import { startMotion } from "../../lib/motion";
import { usePresence } from "../../lib/presence";
import "./appsgrid.css";
import { call, on, startShellProvider } from "../../lib/bridge";
import type { AppGridItem } from "../../gen/AppGridItem";
import { AppIcon, appIconKey } from "../../lib/components/AppIcon";
import { Button } from "../../lib/components/Button";

export const MAKE_NOT_READY = "Making apps isn't ready yet. It's coming in a later update.";
export const APP_STORE_ID = "org.pikkoos.AppStore.desktop";

/** The remove question, in the exact words. */
export function removeQuestion(name: string): string {
  return `Remove ${name}? Your other apps stay as they are.`;
}

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

type Section = { id: string; title: string; apps: AppGridItem[]; removable: boolean };

/** The next tile in `dir` from `from`: the nearest one in that direction (rows for up and down, the
 * same row for left and right), so it works across sections and any width. */
function neighbour(from: HTMLElement, dir: "left" | "right" | "up" | "down"): HTMLElement | null {
  const all = Array.from(document.querySelectorAll<HTMLElement>(".open"));
  const a = from.getBoundingClientRect();
  const cx = a.left + a.width / 2;
  const cy = a.top + a.height / 2;
  let best: HTMLElement | null = null;
  let bestScore = Infinity;
  for (const el of all) {
    if (el === from) continue;
    const r = el.getBoundingClientRect();
    const x = r.left + r.width / 2;
    const y = r.top + r.height / 2;
    const sameRow = Math.abs(y - cy) < a.height / 2;
    let score: number;
    if (dir === "left" || dir === "right") {
      const dx = dir === "right" ? x - cx : cx - x;
      if (!sameRow || dx <= 0) continue;
      score = dx;
    } else {
      const dy = dir === "down" ? y - cy : cy - y;
      if (sameRow || dy <= 0) continue;
      score = dy * 1000 + Math.abs(x - cx);
    }
    if (score < bestScore) {
      bestScore = score;
      best = el;
    }
  }
  return best;
}

function AppsGrid() {
  const [builtin, setBuiltin] = useState<AppGridItem[]>([]);
  const [made, setMade] = useState<AppGridItem[]>([]);
  const [web, setWeb] = useState<AppGridItem[]>([]);
  const [store, setStore] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const [notice, setNotice] = useState("");
  const [makeNote, setMakeNote] = useState("");
  const [draft, setDraft] = useState("");
  const [removing, setRemoving] = useState<AppGridItem | null>(null);
  // The question stays drawn (as `leaving`) while its exit plays.
  const askPresence = usePresence(removing !== null);
  const keptRemoving = useRef<AppGridItem | null>(null);
  if (removing) keptRemoving.current = removing;
  const askShown = removing ?? (askPresence.leaving ? keptRemoving.current : null);
  const titleRef = useRef<HTMLHeadingElement>(null);
  const notNowRef = useRef<HTMLButtonElement>(null);
  const returnTo = useRef<string | null>(null);

  const close = () => void call({ call: "surface_close" }).catch(() => undefined);

  useEffect(() => {
    const offs = [
      on("apps_grid", (d) => {
        setBuiltin(d.builtin);
        setMade(d.made);
        setWeb(d.web);
        setStore(d.store);
        setLoaded(true);
      }),
    ];
    // The heading has the focus as it opens, so a screen reader says what
    // opened.
    titleRef.current?.focus();
    call({ call: "surface_ready" }).catch(() => undefined);
    return () => offs.forEach((off) => off());
  }, []);

  /** Esc closes the question first (the host closes the whole grid itself,
   * from anywhere). */
  useEffect(() => {
    const escape = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      if (removing) closeAsk();
      else close();
    };
    document.addEventListener("keydown", escape);
    return () => document.removeEventListener("keydown", escape);
  }, [removing]);

  useEffect(() => {
    if (removing) notNowRef.current?.focus();
  }, [removing]);

  const closeAsk = () => {
    setRemoving(null);
    const sel = returnTo.current;
    returnTo.current = null;
    if (sel) window.setTimeout(() => document.querySelector<HTMLElement>(sel)?.focus(), 0);
  };

  const launch = (desktopId: string) => {
    setNotice("");
    call({ call: "apps_launch", args: { desktop_id: desktopId } }).catch((e: unknown) => setNotice(message(e)));
  };

  const setPinned = (app: AppGridItem, on: boolean) => {
    const apply = (list: AppGridItem[]) => list.map((a) => (a.desktop_id === app.desktop_id ? { ...a, pinned: on } : a));
    setNotice("");
    setBuiltin(apply);
    setMade(apply);
    setWeb(apply);
    call({ call: "apps_pin", args: { desktop_id: app.desktop_id, on } }).catch((e: unknown) => {
      const undo = (list: AppGridItem[]) => list.map((a) => (a.desktop_id === app.desktop_id ? { ...a, pinned: !on } : a));
      setBuiltin(undo);
      setMade(undo);
      setWeb(undo);
      setNotice(message(e));
    });
  };

  const askRemove = (app: AppGridItem) => {
    returnTo.current = `[data-remove="${CSS.escape(app.desktop_id)}"]`;
    setRemoving(app);
  };

  const remove = () => {
    const app = removing;
    if (!app) return;
    closeAsk();
    setNotice("");
    call({ call: "apps_remove", args: { id: app.desktop_id } }).catch((e: unknown) => setNotice(message(e)));
  };

  /** Describe an app to make: answered here, nothing is sent (phase 2). */
  const make = (e: Event) => {
    e.preventDefault();
    setMakeNote(MAKE_NOT_READY);
  };

  const keys = (e: KeyboardEvent) => {
    const t = e.target;
    if (!(t instanceof HTMLElement) || !t.classList.contains("open")) return;
    const dir = ({ ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" } as const)[
      e.key as "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown"
    ];
    if (!dir) return;
    e.preventDefault();
    neighbour(t, dir)?.focus();
  };

  const sections: Section[] = [
    { id: "builtin", title: "Built in", apps: builtin, removable: false },
    { id: "made", title: "Made by you", apps: made, removable: true },
    { id: "web", title: "From the web", apps: web, removable: true },
  ].filter((s) => s.apps.length > 0);

  return (
    <>
      <main class="apps" aria-label="Apps" onKeyDown={keys}>
        <div class="top">
          <h1 tabIndex={-1} ref={titleRef}>
            Apps
          </h1>
          <div class="top-actions">
            {store && <Button onClick={() => launch(APP_STORE_ID)}>Get more apps</Button>}
            <Button onClick={close}>Close</Button>
          </div>
        </div>

        <form class="make" onSubmit={make}>
          <label for="make-box" class="make-label">
            Describe an app to make
          </label>
          <div class="make-row">
            <input
              id="make-box"
              class="make-field"
              type="text"
              autocomplete="off"
              spellcheck={false}
              value={draft}
              onInput={(e) => setDraft(e.currentTarget.value)}
            />
            <button type="submit" class="btn go">
              Make it
            </button>
          </div>
          <p class="make-note" role="status">
            {makeNote}
          </p>
        </form>

        {sections.map((s) => (
          <section key={s.id} aria-labelledby={`h-${s.id}`}>
            <h2 id={`h-${s.id}`}>{s.title}</h2>
            <ul class="grid">
              {s.apps.map((app) => {
                return (
                  <li key={app.desktop_id} class="cell">
                    <button type="button" class="open" onClick={() => launch(app.desktop_id)}>
                      <AppIcon class="icon" name={app.name} icon={appIconKey(app.desktop_id)} />
                      <span class="name" dir="auto">
                        {app.name}
                      </span>
                    </button>
                    <div class="cell-actions">
                      <button
                        type="button"
                        class="pin"
                        role="switch"
                        aria-checked={app.pinned ? "true" : "false"}
                        aria-label={`Pin ${app.name} to the dock`}
                        onClick={() => setPinned(app, !app.pinned)}
                      >
                        <span class="pin-knob" aria-hidden="true" />
                      </button>
                      {s.removable && (
                        <button type="button" class="remove" data-remove={app.desktop_id} aria-label={`Remove ${app.name}`} onClick={() => askRemove(app)}>
                          Remove
                        </button>
                      )}
                    </div>
                  </li>
                );
              })}
            </ul>
          </section>
        ))}

        {loaded && sections.length === 0 && <p class="empty">No apps are installed yet.</p>}

        <p class="notice" role="status">
          {notice}
        </p>
      </main>

      {askShown && (
        <div
          key={askPresence.opens}
          class={askPresence.leaving ? "veil leaving" : "veil"}
          inert={askPresence.leaving}
          onPointerDown={(e) => {
            if (e.target === e.currentTarget) closeAsk();
          }}
        >
          <div class="ask" role="alertdialog" aria-modal="true" aria-labelledby="ask-text">
            <p id="ask-text" class="ask-text" dir="auto">
              {removeQuestion(askShown.name)}
            </p>
            <div class="actions">
              <Button primary onClick={remove}>
                Remove
              </Button>
              <Button btnRef={notNowRef} onClick={closeAsk}>
                Not now
              </Button>
            </div>
          </div>
        </div>
      )}
    </>
  );
}

// Opens and closes with the host: see lib/motion.ts.
startMotion();
const root = document.getElementById("root");
if (root) render(<AppsGrid />, root);
// What the app grid shows, for the assistant to read (see-only).
startShellProvider("appgrid");
