// Websites: "Add a website as an app". The address is the one thing a person
// types here; the host checks it (https only, a real site name, no password in
// it) and answers in plain words. Adding or removing writes or deletes only a
// launcher Pikko made, so it needs no approval.
import { useState } from "preact/hooks";
import { appCall } from "../../lib/appbridge";
import { Button } from "../../lib/components/Button";
import type { WebAppView } from "./types";

export function WebApps({ apps, onChange }: { apps: WebAppView[] | null; onChange(list: WebAppView[]): void }) {
  const [name, setName] = useState("");
  const [site, setSite] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const words = (e: unknown): string => (e instanceof Error ? e.message : String(e));

  const add = async (e: Event) => {
    e.preventDefault();
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const r = (await appCall({ call: "store_web_app_add", args: { name: name.trim(), site: site.trim() } })) as {
        web_apps: WebAppView[];
      };
      onChange(r.web_apps);
      setName("");
      setSite("");
    } catch (err) {
      setError(words(err));
    } finally {
      setBusy(false);
    }
  };

  const remove = async (id: string) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const r = (await appCall({ call: "store_web_app_remove", args: { id } })) as { web_apps: WebAppView[] };
      onChange(r.web_apps);
    } catch (err) {
      setError(words(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section class="websites" aria-label="Websites">
      <h2>Add a website as an app</h2>
      <form class="webform" onSubmit={(e) => void add(e)}>
        <label for="web-name">Name</label>
        <input
          id="web-name"
          type="text"
          maxLength={40}
          autocomplete="off"
          value={name}
          onInput={(e) => setName((e.currentTarget as HTMLInputElement).value)}
        />
        <label for="web-site">Website</label>
        <input
          id="web-site"
          type="text"
          inputMode="url"
          maxLength={2000}
          placeholder="https://example.com"
          autocomplete="off"
          value={site}
          onInput={(e) => setSite((e.currentTarget as HTMLInputElement).value)}
        />
        <button type="submit" class="btn go" aria-disabled={busy ? "true" : undefined}>
          Add website
        </button>
      </form>
      {error !== null ? (
        <p class="error" role="alert">
          {error}
        </p>
      ) : null}
      {apps === null ? null : apps.length === 0 ? (
        <p class="empty">No websites added yet.</p>
      ) : (
        <ul class="rows" aria-label="Websites you added">
          {apps.map((a) => (
            <li key={a.id} class="row">
              <span class="row-main static">
                <span class="row-text">
                  <span class="row-name">{a.name}</span>
                  <span class="row-sum">{a.site}</span>
                </span>
              </span>
              <Button busy={busy} aria-label={`Remove ${a.name}`} onClick={() => void remove(a.id)}>
                Remove
              </Button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
