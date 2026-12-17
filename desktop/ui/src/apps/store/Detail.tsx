// One app's page: where it comes from (with a switcher when it exists in
// several sources), its size, what it may do (the strongest first) and the
// one Install button. The question itself appears on the dock, never here.
import { useEffect, useState } from "preact/hooks";
import { appCall } from "../../lib/appbridge";
import { Button } from "../../lib/components/Button";
import { Segmented } from "../../lib/components/Segmented";
import {
  type Ask,
  type DetailView,
  type EntryView,
  type Pending,
  type RowView,
  type Source,
  sourceKey,
  WAITING_WORDS,
} from "./types";

interface Props {
  entry: EntryView;
  row: RowView | null;
  icon: string;
  pending: Pending | null;
  /** The apps installed now, as `source:id` keys. */
  installed: Set<string>;
  onBack(): void;
  onSource(entry: EntryView): void;
  ask: Ask;
}

export function Detail({ entry, row, icon, pending, installed, onBack, onSource, ask }: Props) {
  const [detail, setDetail] = useState<DetailView | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setDetail(null);
    setError(null);
    let live = true;
    appCall({ call: "store_detail", args: { source: entry.source as Source, id: entry.id } }).then(
      (d) => {
        if (live) setDetail(d as DetailView);
      },
      (e: unknown) => {
        if (live) setError(e instanceof Error ? e.message : String(e));
      },
    );
    return () => {
      live = false;
    };
  }, [entry.source, entry.id]);

  const all = row ? [row.default, ...row.others] : [entry];
  const key = sourceKey(entry.source, entry.id);
  const isInstalled = installed.has(key);
  const mine = pending?.key === key;
  const busy = pending !== null;
  const source = entry.source as Source;

  return (
    <article class="detail" aria-label={detail?.name ?? entry.name}>
      <button type="button" class="back" onClick={onBack}>
        Back
      </button>
      <header class="detail-head">
        <img class="app-icon big" src={icon} alt="" width={72} height={72} />
        <div>
          <h2 data-part="name">{detail?.name ?? entry.name}</h2>
          <p class="source" data-part="source">
            From: {entry.source_label}
          </p>
        </div>
      </header>
      <p class="detail-sum">{entry.summary}</p>

      {all.length > 1 ? (
        <Segmented<string>
          label="Where to get it"
          options={all.map((e) => ({ value: e.source, label: e.source_label }))}
          value={entry.source}
          onChange={(s) => {
            const next = all.find((e) => e.source === s);
            if (next) onSource(next);
          }}
        />
      ) : null}

      {error !== null ? (
        <p class="error" role="alert">
          {error}
        </p>
      ) : detail === null ? (
        <p class="hint" role="status">
          Getting the details…
        </p>
      ) : (
        <>
          <p class="sizes">
            {detail.download_text !== "" ? <span>Download: {detail.download_text}</span> : null}
            {detail.installed_text !== "" ? <span>Takes up: {detail.installed_text}</span> : null}
          </p>
          <h3>What it can do</h3>
          <ul class="perms" aria-label="What it can do">
            {detail.permissions.length === 0 ? <li class="perm info">Nothing special.</li> : null}
            {detail.permissions.map((p) => (
              <li key={p.words} class={`perm ${p.level}`} data-level={p.level}>
                {p.words}
              </li>
            ))}
          </ul>
          {detail.needs_snap_service && !isInstalled ? (
            <p class="snapd" data-part="snapd">
              First this installs the Snap service
            </p>
          ) : null}
        </>
      )}

      <div class="actions">
        {isInstalled ? (
          <>
            <span class="installed-mark">Installed</span>
            <Button
              busy={busy}
              onClick={() => void ask(key, { call: "store_remove", args: { source, id: entry.id } })}
            >
              Remove
            </Button>
          </>
        ) : (
          <Button
            primary
            busy={busy || detail === null}
            onClick={() => void ask(key, { call: "store_install", args: { source, id: entry.id } })}
          >
            Install
          </Button>
        )}
        {mine ? (
          <p class="waiting" role="status">
            {pending?.waiting ? WAITING_WORDS : "Asking…"}
          </p>
        ) : null}
      </div>
    </article>
  );
}
