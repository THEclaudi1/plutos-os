// The motion rule of scripts/lint-check.mjs: what in a stylesheet breaks the
// motion system (see the comment there). Pure: text in, problems out.
const MOTION_TIME = /(^|[^\w.-])(\d*\.?\d+)(ms|s)\b/;
const MOTION_EASE = /\b(ease|ease-in|ease-out|ease-in-out|linear|step-start|step-end)\b|cubic-bezier\(|steps\(|linear\(/;
const KEYFRAME_OK = new Set(["opacity", "transform", "scale", "translate", "rotate", "animation-timing-function"]);
// `visibility` is discrete: it only flips when its delay ends, so a hidden thing
// stays out of focus and sight once its fade is done. It costs no layout.
const TRANSITION_OK = new Set(["visibility", "opacity", "transform", "scale", "translate", "rotate", "background-color", "color", "border-color", "outline-color", "none"]);
export const motionProblems = (file, text) => {
  const lines = text.split("\n");
  const out = [];
  const lineAt = (index) => text.slice(0, index).split("\n").length;
  const excused = (n) => /motion-exception/.test(lines[n - 1] ?? "") || /motion-exception/.test(lines[n - 2] ?? "");
  const decl = /(^|[;{}\s])((?:-webkit-)?(?:transition|animation)(?:-(?:duration|timing-function|delay|property))?)\s*:\s*([^;}]*)/g;
  for (const m of text.matchAll(decl)) {
    const [, , prop, value] = m;
    const n = lineAt(m.index + m[1].length);
    if (excused(n)) continue;
    const bare = value.replace(/var\([^)]*\)/g, "").replace(/\/\*.*?\*\//g, "");
    const t = prop.replace("-webkit-", "");
    if (t !== "transition-property" && (MOTION_TIME.test(bare.replace(/\b0m?s\b/g, "")) || MOTION_EASE.test(bare))) {
      out.push(`${file}:${n}: ${prop}: ${value.trim()}  (use --dur-* / --ease-* / --anim-* from tokens.css, or add "motion-exception: why")`);
    }
    if (t === "transition" || t === "transition-property") {
      for (const item of value.split(/,(?![^(]*\))/)) {
        const first = item.trim().split(/\s+/)[0] ?? "";
        if (first && !first.startsWith("var(") && !/^[\d.]/.test(first) && !TRANSITION_OK.has(first)) {
          out.push(`${file}:${n}: transition of "${first}" (only opacity, transform, scale, translate, rotate and colours; or add "motion-exception: why")`);
        }
      }
    }
  }
  for (const k of text.matchAll(/@keyframes\s+[\w-]+\s*\{((?:[^{}]*\{[^{}]*\})*)\s*\}/g)) {
    const start = k.index + k[0].indexOf("{");
    for (const d of k[1].matchAll(/([\w-]+)\s*:[^;}]*[;}]?/g)) {
      const n = lineAt(start + 1 + d.index);
      if (!KEYFRAME_OK.has(d[1]) && !excused(n)) {
        out.push(`${file}:${n}: keyframes animate "${d[1]}" (only opacity, transform, scale, translate and rotate; or add "motion-exception: why")`);
      }
    }
  }
  return out;
};
