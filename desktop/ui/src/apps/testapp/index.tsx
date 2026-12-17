// The test app (test-hooks builds only, never packaged): a page that holds a
// counter, so the rig can see what survives an app being hidden. The counter
// starts at a random number; it is kept with the window on every change and
// shown in the window's title ("Count N"), which the rig reads. A restored
// page takes the kept number back instead of starting a new one. Ctrl+N adds
// ten, so that the rig sees a shortcut reach the page. As every app's page, it
// gives the assistant its tree (PAP) while it is read.
import { useEffect, useState } from "preact/hooks";
import { Button } from "../../lib/components/Button";
import { type AppApi, startApp } from "../_shell";
import { startPap } from "../_shell/pap";

function Counter({ app }: { app: AppApi }) {
  const [count, setCount] = useState(() => {
    const kept = Number.parseInt(app.restored ?? "", 10);
    return Number.isSafeInteger(kept) ? kept : 100000 + Math.floor(Math.random() * 900000);
  });
  useEffect(() => {
    app.saveState(String(count));
    app.setTitle(`Count ${count}`);
  }, [app, count]);
  useEffect(() => {
    startPap();
  }, []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.ctrlKey || e.altKey || e.shiftKey || e.key.toLowerCase() !== "n") return;
      e.preventDefault();
      setCount((n) => n + 10);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  return (
    <main>
      <p>Count {count}</p>
      <Button primary onClick={() => setCount((n) => n + 1)}>
        Add one
      </Button>
    </main>
  );
}

startApp((app) => <Counter app={app} />);
