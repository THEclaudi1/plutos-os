// The Plutos logo, "Heart p": a lowercase p whose hole is Pluto's heart, and a
// haze moon dot beside it for the assistant. Drawn in a 100x100 box; the p
// takes the text colour (currentColor), the moon is always haze.
//
//   <Logo size={20} />                   resting, as in the menu bar
//   <Logo size={40} play />              builds itself in 1.5 s, once, then holds
//   <Logo size={18} thinking />          the moon orbits while the assistant works
//   <Logo size={36} wordmark play />     the p and "plutos" beside it
//
// The motion is in logo.css (opacity, scale, rotate and translate only; the
// durations are tokens). With reduced motion every state shows the finished
// logo, still. The same drawing is brand/plutos-mark.svg: keep them together.
import { h } from "preact";
import { useId } from "preact/hooks";
import "../logo.css";

/** Pluto's heart, a path around (0, 0); the mask places it in the bowl. */
const HEART = "M0 10C-14 0-14-12-6-12-2-12 0-9 0-7 0-9 2-12 6-12 14-12 14 0 0 10Z";

interface MarkProps {
  size?: number;
  /** Play the 1.5 s build once, then hold. */
  play?: boolean;
  /** The moon orbits (and the heart beats) while the assistant works. */
  thinking?: boolean;
  /** A class for the svg (its colour, margins). */
  class?: string;
  /** Spoken name; omitted, the mark is decorative. */
  label?: string;
}

/** Just the p and its moon. */
export function LogoMark({ size = 24, play = false, thinking = false, class: cls, label }: MarkProps) {
  const id = `lg${useId().replace(/[^\w-]/g, "")}`;
  const state = play ? " play" : thinking ? " think" : "";
  return (
    <svg
      class={`logo${state}${cls ? ` ${cls}` : ""}`}
      width={size}
      height={size}
      viewBox="0 0 100 100"
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : "true"}
      focusable="false"
    >
      <defs>
        <mask id={id} maskUnits="userSpaceOnUse" x="-20" y="-20" width="140" height="140">
          <rect x="-20" y="-20" width="140" height="140" fill="#fff" />
          <g transform="translate(60 45) rotate(-8) scale(1.12)">
            <path class="ht" d={HEART} fill="#000" />
          </g>
        </mask>
      </defs>
      <g fill="currentColor" mask={`url(#${id})`}>
        <rect class="st" x="16" y="13" width="24" height="84" rx="12" />
        <circle class="bw" cx="60" cy="45" r="32" />
      </g>
      <g class="ob">
        <circle class="mn" cx="92" cy="9" r="7.5" fill="#8CCBEA" />
      </g>
    </svg>
  );
}

interface Props extends MarkProps {
  /** Show "plutos" beside the p. */
  wordmark?: boolean;
}

/** The logo; with `wordmark`, the p and the word as one lockup. */
export function Logo({ wordmark = false, ...rest }: Props) {
  if (!wordmark) return <LogoMark {...rest} />;
  const state = rest.play ? " play" : rest.thinking ? " think" : "";
  return (
    <span class={`logo-lockup${state}`} role="img" aria-label={rest.label ?? "Plutos"}>
      <LogoMark {...rest} label={undefined} />
      <span class="logo-word" aria-hidden="true">
        {[..."plutos"].map((c, i) => h("span", { key: i }, c))}
      </span>
    </span>
  );
}
