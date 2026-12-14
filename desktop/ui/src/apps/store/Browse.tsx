// Discover: one search over Ubuntu, the Snap Store and Flathub (plus apps
// already here). Every row says where it comes from; when the same app is in
// several sources the best-maintained one is the default and the others are
// offered as "Also in" chips. Listings are data: names and summaries are shown
// as text and trigger nothing.
import { useState } from "preact/hooks";
import type { EntryView, Reach, RowView } from "./types";

export const SUGGESTIONS = ["Browser", "Photos", "Video", "Music", "Office", "Games", "Chat", "Writing"];

interface Props {
  query: string;
  setQuery(q: string): void;
  rows: RowView[] | null;
  reach: Reach | null;
  message: string | null;
  searching: boolean;
  onSearch(q: string): void;
  onOpen(entry: EntryView, row: RowView | null): void;
}

function Icon({ src }: { src: string }) {
  return <img class="app-icon" src={src} alt="" width={48} height={48} />;
}

export function Browse({ query, setQuery, rows, reach, message, searching, onSearch, onOpen }: Props) {
  const [touched, setTouched] = useState(false);
  const submit = (e: Event) => {
    e.preventDefault();
    setTouched(true);
    if (query.trim() !== "") onSearch(query.trim());
  };
  return (
    <section class="browse" aria-label="Discover">
      <form class="searchbar" role="search" onSubmit={submit}>
        <label class="sr" for="store-q">
          Search for apps
        </label>
        <input
          id="store-q"
          type="search"
          maxLength={100}
          placeholder="Search for apps"
          value={query}
          autocomplete="off"
          onInput={(e) => setQuery((e.currentTarget as HTMLInputElement).value)}
        />
        <button type="submit" class="go">
          Search
        </button>
      </form>

      {reach?.offline_line ? (
        <p class="note" role="status">
          {reach.offline_line}
        </p>
      ) : null}
      {reach?.snap_line ? (
        <p class="note" role="status">
          {reach.snap_line}
        </p>
      ) : null}
      {message ? (
        <p class="note" role="status">
          {message}
        </p>
      ) : null}

      {rows === null ? (
        <div class="suggest" role="group" aria-label="Ideas">
          {SUGGESTIONS.map((s) => (
            <button
              key={s}
              type="button"
              class="chip"
              onClick={() => {
                setQuery(s);
                setTouched(true);
                onSearch(s);
              }}
            >
              {s}
            </button>
          ))}
          <p class="hint">
            {touched && searching ? "Searching…" : "Search Ubuntu, the Snap Store and Flathub in one place."}
          </p>
        </div>
      ) : rows.length === 0 ? (
        <p class="empty" role="status">
          Nothing found. Try another word.
        </p>
      ) : (
        <ul class="rows" aria-label="Results" aria-busy={searching ? "true" : "false"}>
          {rows.map((row) => (
            <li key={`${row.default.source}:${row.default.id}`} class="row">
              <button type="button" class="row-main" onClick={() => onOpen(row.default, row)}>
                <Icon src={row.default.icon} />
                <span class="row-text">
                  <span class="row-name" data-part="name">
                    {row.default.name}
                  </span>
                  <span class="row-sum">{row.default.summary}</span>
                  <span class="row-meta">
                    <span class="source" data-part="source">
                      {row.default.source_label}
                    </span>
                    {row.default.verified ? <span class="verified">Verified publisher</span> : null}
                    {row.default.size_text !== "" ? <span>{row.default.size_text}</span> : null}
                  </span>
                </span>
              </button>
              {row.others.length > 0 ? (
                <div class="also" role="group" aria-label={`${row.default.name} is also in`}>
                  <span class="also-label">Also in:</span>
                  {row.others.map((o) => (
                    <button key={o.source} type="button" class="chip" onClick={() => onOpen(o, row)}>
                      {o.source_label}
                    </button>
                  ))}
                </div>
              ) : null}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
