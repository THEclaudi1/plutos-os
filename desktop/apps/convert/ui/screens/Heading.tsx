// A screen's heading: it takes focus when the screen arrives, so a keyboard or
// screen-reader user starts reading at the top of the new screen.
import type { ComponentChildren } from "preact";
import { useEffect, useRef } from "preact/hooks";

export function Heading({ children }: { children: ComponentChildren }) {
  const ref = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    ref.current?.focus();
  }, []);
  return (
    <h1 ref={ref} tabIndex={-1} class="cv-h">
      {children}
    </h1>
  );
}
