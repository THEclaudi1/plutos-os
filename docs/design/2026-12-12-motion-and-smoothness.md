# Motion and smoothness

Date: 2026-12-12. Branch `ui-motion` (PR into `ui-typography`, #22).
The founder said the interface "doesn't look cool and smooth". This is about
timing, easing and smoothness, not colour: the brand look is not picked, and
the product keeps its current names until it becomes Plutos.

## What changed, in one paragraph

Before this branch almost nothing in the desktop shell moved: panels and
dialogs appeared and vanished in one frame, a banner slid in for 180 ms with
its own curve, and the rest was a handful of unrelated durations (120 ms,
150 ms, 160 ms, 0.1 s, 0.15 s, 0.2 s, and three different pulse speeds). Now
there is one small motion system in `desktop/ui/src/lib/tokens.css`, panels
grow in and leave faster than they came, every animation touches only
`opacity`, `scale` and `translate`, reduced motion becomes a quick fade, and a
lint rule and tests keep it that way.

## 1. The motion system

### Tokens (`tokens.css`)

| Token | Value | Used for |
|---|---|---|
| `--dur-fast` | 120 ms | hover and press, a knob sliding, **every exit** |
| `--dur-base` | 200 ms | menus, popovers, cards, toasts, banners, assistant turns (enter) |
| `--dur-slow` | 280 ms | the big surfaces: command bar, control centre, history, wallpaper picker, Apps grid, overview, dialogs (enter) |
| `--ease-standard` | `cubic-bezier(0.2, 0, 0, 1)` | state changes that stay put |
| `--ease-enter` | `cubic-bezier(0.05, 0.7, 0.1, 1)` | things arriving: quick start, soft landing |
| `--ease-exit` | `cubic-bezier(0.3, 0, 0.8, 0.15)` | things leaving: gentle start, quick end |
| `--ease-spring` | `cubic-bezier(0.34, 1.25, 0.64, 1)` | a dialog or card that lands (one small overshoot) |
| `--m-scale`, `--m-scale-lg`, `--m-rise` | 0.96, 0.98, 8 px | how far things grow and travel |
| `--dur-loop`, `--ease-loop` | 1400 ms, ease-in-out | the slow breath of a working dot (opacity only) |

`--anim-pop-in`, `-pop-out`, `-panel-in`, `-panel-out`, `-rise-in`, `-rise-out`,
`-lift-in`, `-land-in`, `-fade-in`, `-fade-out` are ready-made `animation`
values; the keyframes are in `motion.css`. They use the individual `scale` and
`translate` properties, not `transform`, because several surfaces centre
themselves with `transform: translate(-50%)` and an animated `transform` would
cancel that. (WebKitGTK has had the individual properties since 2.34;
Ubuntu 26.04 ships 2.5x.)

An exit is one step shorter than the enter and uses the exit curve, so it never
feels slower than what the person did. Every exit is `--dur-fast`.

### Where it is applied

| Surface | Enter | Exit |
|---|---|---|
| Command bar and Ask (cmdbar) | panel grow from the top centre, 280 ms | 120 ms |
| Control centre, notification history | panel grow from the top right corner, 280 ms | 120 ms |
| Wallpaper picker | panel grow, 280 ms | 120 ms |
| Apps grid, overview | the whole-screen tint fades (a full-screen element is never scaled: its edges would show), the icons lift 8 px | fade, 120 ms |
| Screenshot bar | pop from the bottom centre | pop out |
| Dialogs (first-plug, power) | land on the spring, 280 ms | pop out, 120 ms, when the host asks for the exit before it closes the window (the host asks first: `close_with_exit`) |
| Toasts | lift in (bottom) or rise in (top), 200 ms | lift or rise back out, 120 ms, on the same ask |
| Banners (notifications) | rise 8 px, 200 ms | fade 120 ms, and the cards below glide up (FLIP, `translate`) |
| Menus and popovers (cmdbar Actions, menu bar menu, app menus, keyboard layout picker and About) | pop from the corner they hang from, 200 ms | pop out in 120 ms (`usePresence`), then removed; none under reduced motion |
| Apps grid remove question | tint fades in, card lands on the spring | tint fades out and the card pops out in 120 ms (`usePresence`) |
| Assistant turns in the command bar, first-run steps | lift in, 200 ms | none |
| Assistant approval cards (dock) | land on the spring | none |
| Settings switches, first-run switch, OSD and camera bars, Photos view | 120 ms `standard` | |

### How a panel closes with an animation

A panel is a layer-shell window the host hides (`hide_panel`). The page cannot
animate its own disappearance, so the host asks first:

1. `hide_panel` asks the page to play its exit (`window.__pikkoMotion("exit")`,
   through the call-function API, the state passed as data, never spliced into
   the script) and starts a timer of `panel::EXIT` (140 ms: the fast step and a frame).
2. When it fires, the old `hide_panel` body runs as `hide_panel_now`, so the
   view-freeing rules (`FREE_AFTER`, freed at once for the Apps grid, overview
   and screenshot bar) are unchanged, only 140 ms later.
3. Opening it again before then cancels the exit; showing a hidden panel asks
   its page to play the enter again (a hidden panel is not destroyed, so
   nothing remounts to start an animation). The page also plays the enter by
   itself when it first becomes visible (`visibilitychange`), so the first open
   of a freshly loaded page animates too.
4. Safety: a page that never defines `__pikkoMotion` ignores the ask and is
   hidden 140 ms later, as before; an enter that never plays leaves the surface
   drawn at rest; a stale "exit" is cleared on every show, so a panel cannot be
   left invisible. A window the compositor took away (its screen went) and
   another panel opening are hidden at once, with no exit.

`ui/tests/motion.spec.ts` checks that `panel::EXIT` stays within a frame of
`--dur-fast`.

### Lint (`scripts/lint-check.mjs`, `scripts/motion-lint.mjs`)

A raw duration or easing in a stylesheet is an error unless the line, or the
line above, says `motion-exception: why`. Keyframes may name only `opacity`,
`transform`, `scale`, `translate` and `rotate`; a transition may name those or
a colour, never a size, a position or `all`. `lint-fixtures/motion.css`
marks each line the rule must flag and none other, like #22's type rule.
`tokens.css` and the two legacy stylesheets (menu bar, dock) are skipped, as
#22 skips them for type.

### Reduced motion

Two sources, both honoured: the Pikko setting (Settings, Accessibility,
"Reduce motion", which writes GNOME's `enable-animations`; the host sends it as
the `a11y` event and `a11y.ts` sets `data-reduce-motion` on `<html>`) and the
system's `prefers-reduced-motion`. Under either, the three distances become
zero and `--dur-base` and `--dur-slow` become `--dur-fast`, so a panel
that opens or closes is a 120 ms crossfade. On a page that does not play
`motion.ts`, every animation and transition takes no time, as before;
loops stay stopped; a banner that goes is dropped at once and the others
jump. Built-in apps keep their own `prefers-reduced-motion` rule (no motion at
all).

### Windows: can labwc animate them?

Not without changing the compositor, and upstream will not.

- Ubuntu 26.04 (Resolute) ships labwc 0.9.3 (Launchpad); the repo's design
  doc, section 6.3, already records that, and the decision to maintain a
  `pikko-labwc` patch set.
- labwc has no configuration for open, close, minimise or move animations. Its
  README presents the project as deliberately plain ("no bling"), and the
  upstream request for fade and dim effects (labwc issue 2019) was closed by a
  maintainer as "expressly contrary to the intent of the project", pointing to
  Wayfire. The 0.8 to 0.9 and later release notes list none.
- The mechanism exists in wlroots: the scene graph can fade a window's node,
  and a close needs a copy of the window's last buffer kept after the surface is
  gone. Another project plans exactly that as a patch on labwc 0.8.3
  (yantrik-os issue 1597). It is a patch to the compositor, which this work was
  told not to do.
- What can be done without touching labwc: the shell's own surfaces (all of the
  above) animate; app windows open and close instantly. If window motion
  matters, the vehicle is the `pikko-labwc` patch set (a ~150-line open/close
  fade in the scene graph, with the same reduced-motion switch), offered
  upstream first. That is a decision for the founder, not part of this branch.

Update, branch `labwc-window-anim`: patch 0011 of `os/pikko-labwc` now does it.
Windows fade and scale on open (200 ms, 96% to 100%, enter curve), close (140 ms,
to 98%, exit curve), minimise and restore (to 90% toward the bottom of the
window). It plays on a copy of the window's scene graph that holds its own
buffer locks, steps from the output frame handler, skips fullscreen windows,
layer-shell surfaces, popups and menus, and is switched by
`<theme><animations>` in rc.xml, which the session composes from Reduce motion.

## 2. Stutter

### How it was looked for

- Read every stylesheet and every script for the candidates in the brief.
- Ran the Playwright suite and new measurements in WebKit on the GitHub runner
  (`tools/remote-test.sh`), where layout, script and frame pacing on the main
  thread are real and the GPU is not (software rendering).
- The session rig (labwc, headless, the real WebKitGTK shell) has no frame
  counter and no hook to run a script in a page, so it cannot record frame
  times today. the numbers below are page-level.

### Candidates, and what was found

| Candidate | Verdict | Evidence |
|---|---|---|
| WebKit compositing mode and hardware acceleration | Not set anywhere; defaults apply. Could not be judged without a GPU | No `HardwareAccelerationPolicy` and no `WEBKIT_*` variable in the host except the inspector and sandbox ones. The webkit6 binding has only `Always` and `Never` (no on-demand policy), so the "first animation switches the page into accelerated mode" theory is not available to test. `PIKKO_WEBKIT_ACCEL=always\|never` lets it be A/B tested on hardware |
| `backdrop-filter` on large surfaces | Absent | No `backdrop-filter`, `will-change` or `@font-face` in `desktop/ui/src`; the design uses solid tints over windows (`--tint-opacity`) |
| Box-shadow and filter animations | None | Shadows (`0 30px 80px -20px`) and `filter: brightness` are static; nothing animated them |
| Layout-affecting transitions | **Found and fixed** | OSD fill and the camera mic meter transitioned `width`; both now `translate` |
| Reduced-motion rule | **Found and fixed** | The old rule set every duration to 0, so a panel could not even fade; now a 120 ms crossfade |
| Inconsistent loops | **Fixed** | Pulses ran at 1.2, 1.4 and 1.6 s; now `--dur-loop` |
| JS-driven animation and layout thrash | None found | Only `requestAnimationFrame` users are the protect reporter, the sheet grid and PDF. The slider writes `width`/`left` on a drag, but 3000 moves each followed by a layout read cost 90 ms against 89 ms with `translate` on the runner: not a cause, change not made |
| Surface resizes per frame | No | `surface_request_height` is called on layout changes only (banners, menu bar popups, dock). A banner change sends about two bridge calls (13 input-rect and 11 height calls for six changes on the runner) |
| Input-region updates on every pointer move | No | `surface_set_input_rects` is sent from layout effects and a `ResizeObserver`, never from pointer events |
| Timers polling too often | No | Settings polls every 2 to 5 s and only while visible; Music 1 s, Photos 1.5 s, clock 10 s |
| Fonts loading late | No web fonts | All fonts are system families by fontconfig; first-use cost per family is not measurable off the device |
| Cold opens | Plausible, unproven | Apps grid, overview and screenshot bar free their view on every close, the rest after 60 s, so an open creates and loads a view first (runner: 58 to 89 ms to ready, software, shared CPU) |
| Protected-rect reporter | Fine | Cheap when nothing is protected; now widened by 16 px while a finite animation runs, so a moving card stays covered |
| Dock `sync()` | Worth a look, not changed | Runs on every render of the dock: two `getBoundingClientRect` reads and unguarded style writes. The dock is in #21 |

### Fixed

- OSD fill and camera meter: `width` transition replaced by `translate`.
- Reduced motion: a crossfade instead of a blink; loops stay stopped.
- One timing language for every transition, animation and pulse, enforced by the lint rule and tests.
- Panels, dialogs, toasts, banners, menus and cards now have an enter, and panels, banners and the command bar's Actions menu an exit, so nothing pops in or out in one frame.
- Banner removal no longer makes the cards below jump: they glide up with a compositor `translate` (FLIP, measured once per change).
- Protected rectangles stay safe while a card animates.

### Needs real hardware (Intel/AMD iGPU on the founder's machine)

- Whether `PIKKO_WEBKIT_ACCEL=always` or `never` changes smoothness or latency on the Intel/AMD iGPU (start the shell with each and open the command bar, control centre and Apps grid ten times).
- Frame pacing of the 280 ms panel enter with real GPU compositing, and whether a full-screen transparent layer-shell window over the desktop costs a frame on the compositor.
- Cold-open latency of the Apps grid, overview and screenshot bar, whose views are created on every open (consider keeping one warm if it is over about 150 ms).
- First-use font cost (Sora SemiBold, Inter Display, Noto script fallbacks) on the first panel after login.
- The session rig has no frame counter or in-page script hook, so these cannot be recorded there today; a `FrameTimes` test hook would let it.

### Measured, for the record

GitHub runner (ubuntu-24.04, pikko-ui image, WebKit under Playwright, software rendering, shared CPU), run 48928605291, from the `FRAMETIMING` lines of `tests/frame-timing.spec.ts`. Gaps are between animation frames over 600 ms after a panel opens (500 ms for banners); "over33" counts frames slower than two frames at 60 Hz.

| Measurement | ready (ms) | frames | median | p95 | max | over33 |
|---|---|---|---|---|---|---|
| open cmdbar | 77 | 32 | 16 | 26 | 117 | 1 |
| open control | 68 | 36 | 16 | 21 | 44 | 1 |
| open history | 81 | 34 | 16 | 39 | 60 | 2 |
| open wallpaper | 58 | 37 | 16 | 27 | 29 | 0 |
| open overview | 60 | 33 | 16 | 25 | 88 | 1 |
| open appsgrid | 89 | 34 | 16 | 36 | 56 | 2 |
| six banner changes | 564 | 25 | 16 | 32 | 75 | 1 |

Slider drag, 3000 moves each followed by a layout read: `width`/`left` 90 ms, `translate` 89 ms. The occasional 44 to 117 ms gap lines up with the first paint of a freshly loaded page on a busy shared CPU; the same test on a Mac showed no gap over 18 ms. These numbers say the new motion adds no long main-thread work. They say nothing about the GPU.

### Tests

- Linux runner, full UI suite at 5ae04b8 (lint, typecheck, every Playwright spec): 374 passed, 0 failed, no golden diffs (run 48929835799). The first run, at ec2daab, gave 373 passed (run 48928605291).
- Linux runner, Rust at 000e029: clippy `-D warnings` with and without test-hooks, then the rig crates' tests; all passed (run 48929893918). The earlier run failed to compile because the webkit6 binding has no on-demand acceleration policy; `PIKKO_WEBKIT_ACCEL` now takes `always` or `never` only.
- New specs: `tests/motion.spec.ts` (34) and `tests/frame-timing.spec.ts` (8). The test harness makes motion instant by default so existing tests and goldens stay stable; the new specs opt in.

## Merging with the open menu bar and dock PRs

- **Menu bar (#19, #20, #24)**: this branch adds one block to
  `menubar.css` (the `.menu, .about` rule gets `transform-origin` and
  `animation: var(--anim-pop-in)`, plus a `.popup.end` origin). The animation is
  on the child, not on `.popup`, because the page measures `.popup` for the
  input region and the window height (`surface_set_input_rects`,
  `surface_request_height`); a scaled wrapper would report a rectangle 4% too small
  for the first 200 ms. Its pulses (`1.2s ease-in-out infinite`) should become
  `var(--dur-loop) var(--ease-loop)`, and once `menubar.css` is off the
  `LEGACY` list the lint will check it.
- **Dock (#21)**: one line in `dock.css` (`.card { animation: var(--anim-land-in) }`). The slide it adds
  maps onto the tokens like this: the 200 ms slide is `var(--dur-base) var(--ease-enter)`,
  the 140 ms hide is `var(--dur-fast) var(--ease-exit)` (the exit curve was an
  `ease-in`); the 150 ms reveal delay and the 500 ms hide delay are
  intent timers, not motion, and should carry `motion-exception: hover intent`.
  Animate its position with `translate`, not `transform`, if the dock keeps a
  `transform` for centring. `opacity 0.2s` on its arming button becomes
  `var(--dur-base) var(--ease-standard)`. Drop `dock.css` from `LEGACY` in
  `lint-check.mjs` when both type and motion are met.
  `protect.ts` already widens a protected card's rectangle by 16 px while any
  finite animation around it runs, so a sliding dock stays covered.

## Left

- The menu bar's menu, app menus, keyboard layout picker and About popup have an exit (`usePresence`). Force quit and the notice have no enter, so no exit.
- Dialogs, toasts and the computer-control bar play their exit before the host closes their window (`Host::close_with_exit`: ask the page, close after `panel::EXIT`; at once under reduced motion). The dock's approval cards are page content with no exit yet.
- Settings is a single scrolling page of sections today, so there is no page switch to animate; the switches' knobs are done.
- The dock's Ask bar is untouched, to stay out of #21.
- Window open and close need the `pikko-labwc` patch set (see above).
