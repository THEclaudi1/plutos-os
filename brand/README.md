# Plutos brand (the look is called "Heart")

## The logo: "Heart p"

A lowercase **p** whose hole is Pluto's heart, with a small haze moon dot beside it for the assistant. It works as a letter, an app icon, and the system menu button.

| File | Use |
|---|---|
| `plutos-lockup-on-dark.svg` / `png/plutos-lockup-on-dark.png` | Mark + wordmark on dark backgrounds (ice p) |
| `plutos-lockup-on-light.svg` / `png/plutos-lockup-on-light.png` | Mark + wordmark on light backgrounds (rust p) |
| `plutos-mark.svg`, `png/plutos-mark-512.png` | Mark alone, rust, transparent |
| `plutos-mark-on-dark.svg`, `png/plutos-mark-on-dark-512.png` | Mark alone, ice, transparent |
| `plutos-mark-ink.svg`, `plutos-mark-white.svg` | One-colour versions for print, stamps and embossing (the moon takes the same colour) |
| `plutos-app-icon.svg`, `png/plutos-app-icon-*.png` | App icon, 1024 down to 16 px |

The lockup SVGs name the Unbounded font; use the PNGs where it can't load. The same drawing is the Preact component `desktop/ui/src/lib/components/Logo.tsx`; keep them together. GRUB and the installer can't run CSS, so they use static PNGs of the finished frame (`os/grub/pikko/logo.png`, `os/calamares/branding/pikko/logo.png`). Plymouth plays the build from PNG frames that `os/plymouth/render-frames.mjs` renders at package build time (not committed).

### Motion

`desktop/ui/src/lib/logo.css` plays the 1.5 s build once (stem, bowl, moon swing, heart opens, "plutos" rises a letter every 60 ms, one heartbeat) in the greeter, first run and About. A "thinking" state orbits the moon wherever the assistant shows it is working (the dock's working card, the command bar, computer control, Files). Reduced motion shows the finished logo. The Plymouth boot screen plays the same build once, then holds; it has no reduce-motion switch.

## Colours

| Name | Hex | Use |
|---|---|---|
| Rust | `#8E3B22` | The logo on light, fills under ice or white text, one-colour icon accents |
| Light rust | `#C98E62` | The accent on dark: primary buttons, highlights, text on Moon |
| Deep rust | `#6B2A17` | Shadows, a second rust |
| Heart ice | `#F4E6D2` | Text on dark, light grounds |
| Haze | `#8CCBEA` | The assistant, the moon dot, focus rings, "on this device" |
| Moon | `#2E2B33` | Dark surfaces |
| Boot black | `#16141A` | The deepest ground: lock screen, boot, text on light rust |

Contrast: ice on Moon 11.3:1, light rust on Moon 5.0:1, haze on Moon 7.9:1, boot black on light rust 6.6:1. Rust on Moon is 1.9:1, so rust is never text or a line on a dark surface.

## Type

- **Wordmark, headings and clocks:** Unbounded (OFL, `desktop/fonts/unbounded`). The wordmark is ExtraBold (800), letter-spacing −0.03em, always lowercase `plutos`.
- **Interface and body:** Inter.
- **Code:** IBM Plex Mono.

## Rules

- Keep clear space around the logo equal to the moon dot's diameter.
- Minimum size: mark 16 px; lockup 96 px wide.
- Don't stretch, rotate, outline, add shadows, or recolour the mark outside the colours above.
- Don't put the rust mark on rust or light-rust backgrounds. Use ice or Moon instead.
- Write the name as **Plutos** in sentences, and **plutos** only in the logo.
