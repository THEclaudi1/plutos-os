#!/usr/bin/env node
// Renders the boot-screen logo build animation as PNG frames, at build time.
//   node render-frames.mjs <outdir>        writes <outdir>/frame-00.png ... frame-NN.png
//   node render-frames.mjs --svg <dir>     writes the SVG frames only (no rsvg-convert)
// The timings, easings and shapes are the board "Heart p, in motion" (the same
// 1.5 s build desktop/ui/src/lib/logo.css plays): stem rises, bowl swells with a
// small overshoot, moon swings in, heart opens, "plutos" rises a letter every
// 60 ms, one heartbeat. Needs rsvg-convert (librsvg2-bin); the Unbounded font
// comes from desktop/fonts/unbounded through a throwaway fontconfig file.
// Colours: boot black #16141A (the ground, not drawn), ice #F4E6D2, haze #8CCBEA.
import { mkdirSync, mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

export const FPS = 30;           // frames per second in the sheet (the script plays them at 50 Hz)
export const FRAMES = 48;        // 0 .. 1.567 s: the build ends at 1.56 s, the last frame is the hold
const ICE = '#F4E6D2';
const HAZE = '#8CCBEA';

// Easings (the shell's tokens, plus CSS "ease" for the segments the board leaves default).
const bez = (x1, y1, x2, y2) => (x) => {
  if (x <= 0) return 0;
  if (x >= 1) return 1;
  const cx = 3 * x1, bx = 3 * (x2 - x1) - cx, ax = 1 - cx - bx;
  const cy = 3 * y1, by = 3 * (y2 - y1) - cy, ay = 1 - cy - by;
  let t = x;
  for (let i = 0; i < 8; i++) {
    const e = ((ax * t + bx) * t + cx) * t - x;
    const d = (3 * ax * t + 2 * bx) * t + cx;
    if (Math.abs(e) < 1e-6 || d === 0) break;
    t -= e / d;
  }
  return ((ay * t + by) * t + cy) * t;
};
const ENTER = bez(0.05, 0.7, 0.1, 1);
const STANDARD = bez(0.2, 0, 0, 1);
const EASE = bez(0.25, 0.1, 0.25, 1);
const LIN = (x) => x;

// Keyframes: [ms, value, easing to the next key]. Same numbers as logo.css (4.2 s cycle * percent).
const track = (keys) => (ms) => {
  if (ms <= keys[0][0]) return keys[0][1];
  for (let i = 0; i < keys.length - 1; i++) {
    const [t0, v0, ease] = keys[i];
    const [t1, v1] = keys[i + 1];
    if (ms <= t1) return v0 + (v1 - v0) * ease((ms - t0) / (t1 - t0));
  }
  return keys[keys.length - 1][1];
};
const stem = track([[0, 0, ENTER], [320, 1, LIN]]);
const bowl = track([[0, 0, LIN], [180, 0, ENTER], [462, 1.06, EASE], [559, 1, LIN]]);
const heart = track([[0, 0, LIN], [479, 0, ENTER], [693, 1.18, EASE], [798, 1, LIN], [1151, 1, EASE],
  [1260, 1.12, EASE], [1369, 1, EASE], [1449, 1.06, EASE], [1533, 1, LIN]]);
const orbit = track([[0, -220, LIN], [378, -220, STANDARD], [1092, 8, EASE], [1218, 0, LIN]]);
const moonScale = track([[0, 0.4, LIN], [378, 0.4, EASE], [924, 1, LIN]]);
const moonFade = track([[0, 0, LIN], [378, 0, EASE], [588, 1, LIN]]);
const letter = (i) => {
  const t0 = 899 + 60 * i, t1 = 1260 + 60 * i;
  return (ms) => ENTER(Math.min(1, Math.max(0, (ms - t0) / (t1 - t0))));
};

// Layout, in pixels. The mark is the 100x100 drawing at 1.92x; the moon swings
// out of that box, so the canvas has room around it.
const W = 360, H = 340;
const MARK = 192, MX = (W - MARK) / 2, MY = 40, K = MARK / 100;
const FONT = 64;                         // wordmark size
const BASE = MY + MARK + 28 + 56;        // baseline: gap 28, line box 1.0 em, ascent offset
// Unbounded ExtraBold advances (em/1000) of p l u t o s, from the vendored font; letter-spacing -0.03em.
const ADV = [824, 334, 792, 619, 801, 767];
const SPACING = -30;
const xs = []; let acc = 0;
for (const a of ADV) { xs.push(acc); acc += a + SPACING; }
const TEXT_W = (acc * FONT) / 1000;
const TX = (W - TEXT_W) / 2;

const HT = 'M0 10C-14 0-14-12-6-12-2-12 0-9 0-7 0-9 2-12 6-12 14-12 14 0 0 10Z';
// Centre of the heart's bounding box, for scaling about it (as transform-box: fill-box does).
const HC = [0, -1];

const f = (n) => +n.toFixed(3);
export function frameSvg(ms) {
  const s = stem(ms), b = bowl(ms), h = heart(ms);
  const ms_ = moonScale(ms), mo = moonFade(ms), rot = orbit(ms);
  const letters = [...'plutos'].map((c, i) => {
    const p = letter(i)(ms);
    if (p <= 0) return '';
    const y = BASE + 0.25 * FONT * (1 - p);
    return `<text x="${f(TX + (xs[i] * FONT) / 1000)}" y="${f(y)}" opacity="${f(p)}">${c}</text>`;
  }).join('');
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">
<defs><mask id="k" maskUnits="userSpaceOnUse" x="-20" y="-20" width="140" height="140"><rect x="-20" y="-20" width="140" height="140" fill="#fff"/>
<g transform="translate(60 45) rotate(-8) scale(1.12)"><path transform="translate(${HC[0]} ${HC[1]}) scale(${f(h)}) translate(${-HC[0]} ${-HC[1]})" d="${HT}" fill="#000"/></g></mask></defs>
<g transform="translate(${MX} ${MY}) scale(${K})">
<g fill="${ICE}" mask="url(#k)">
<rect transform="translate(28 97) scale(1 ${f(s)}) translate(-28 -97)" x="16" y="13" width="24" height="84" rx="12"/>
<circle transform="translate(28 45) scale(${f(b)}) translate(-28 -45)" cx="60" cy="45" r="32"/></g>
<g transform="rotate(${f(rot)} 60 45)" opacity="${f(mo)}"><circle transform="translate(92 9) scale(${f(ms_)}) translate(-92 -9)" cx="92" cy="9" r="7.5" fill="${HAZE}"/></g>
</g>
<g font-family="Unbounded" font-weight="800" font-size="${FONT}" fill="${ICE}">${letters}</g>
</svg>
`;
}

const name = (i) => `frame-${String(i).padStart(2, '0')}`;

function main() {
  const args = process.argv.slice(2);
  const svgOnly = args[0] === '--svg';
  const out = resolve(svgOnly ? args[1] : args[0] ?? '');
  if (!out || out === resolve('')) { console.error('usage: render-frames.mjs [--svg] <outdir>'); process.exit(2); }
  mkdirSync(out, { recursive: true });
  const work = mkdtempSync(join(tmpdir(), 'pikko-frames-'));
  try {
    const here = dirname(fileURLToPath(import.meta.url));
    const fonts = resolve(here, '../../desktop/fonts/unbounded');
    const conf = join(work, 'fonts.conf');
    writeFileSync(conf, `<?xml version="1.0"?><fontconfig><dir>${fonts}</dir><cachedir>${work}/cache</cachedir></fontconfig>`);
    for (let i = 0; i < FRAMES; i++) {
      const svg = frameSvg((i * 1000) / FPS);
      if (svgOnly) { writeFileSync(join(out, `${name(i)}.svg`), svg); continue; }
      const src = join(work, `${name(i)}.svg`);
      writeFileSync(src, svg);
      execFileSync('rsvg-convert', ['-o', join(out, `${name(i)}.png`), src], {
        // PANGOCAIRO_BACKEND=fc makes a Mac look fonts up through fontconfig too.
        env: { ...process.env, FONTCONFIG_FILE: conf, PANGOCAIRO_BACKEND: 'fc' },
      });
    }
  } finally { rmSync(work, { recursive: true, force: true }); }
  console.log(`rendered ${FRAMES} frames to ${out}`);
}
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
