# Menu bar: apps running in the background

Status: phase 2 of the Mac-inspired menu bar · 12 December 2026

**Goal (founder):** "Even better than Mac, with Mac inspiration." When an app keeps working in the background, its icon is in the menu bar. Clicking it gives that app's controls. When the app stops, the icon goes. Nothing runs out of sight, and nothing is hidden silently.

**Builds on:** the menu bar surface (`desktop/ui/src/surfaces/menubar`, `desktop/shell/src/surfaces/menubar.rs`) and the typed bridge (`desktop/bridge`).

## 1. What is in this phase

1. **Now playing**, from MPRIS (`org.mpris.MediaPlayer2.*` on the session bus): a music-note item while a player is playing or paused, with a popover (track, artist, app, Previous, Play/Pause, Next, "Open <app>").
2. **Tray icons from other apps**, over StatusNotifierItem (SNI): the shell is the tray's host (and its watcher when no other program is), reads each item, and shows a click, a menu (dbusmenu) and a "needs attention" dot.
3. **Overflow:** what does not fit collects under a "»" button that opens a list. On a Mac the extras silently vanish behind the notch; here they never do.
4. **Keyboard and screen readers:** every item is a button with an accessible name, in the bar's tab order, with arrow keys between items.

Not in this phase: the microphone, camera and screen-sharing privacy dots, and phone control. The seams for them are in section 6.

## 2. Data model

One event, `background`, carries all of it (`BackgroundView`, `desktop/bridge/src/event.rs`). It is sent when a menu bar's page is ready and on every change, to every menu bar.

```
BackgroundView { media: Option<MediaView>, tray: Vec<TrayView> }
MediaView  { title, artist, app, icon: Option<String>, state: playing|paused,
             can_play, can_pause, can_next, can_previous, can_open }
TrayView   { id, title, tooltip, icon: Option<String>, attention, has_menu }
TrayMenuRow{ id: i32, label, separator, enabled, checked: Option<bool>, heading, depth }
```

- `TrayView.id` is the host's own handle (`t1`, `t2`…) for as long as the item lives. The page never sees a bus name, an object path or a player name.
- `icon` is an address under the page's own folder (`bgicon/<16 hex>.png|svg`). The host serves it (section 4). The page loads only addresses that match that pattern; anything else becomes the title's first letter.
- A tray menu is **flattened**: a submenu is a `heading` row followed by its rows one `depth` deeper. Submenus are shown as headings, not as fly-outs, so one popover and one set of arrow keys serve the whole menu.

Calls (all in the new `background` namespace, allowed to the menu bar only):

| call | args | reply |
|------|------|-------|
| `background_media` | `action`: `previous`, `play_pause`, `next`, `open` | `true` |
| `background_tray_activate` | `id` | `{ menu: bool }` (the page then asks for the menu) |
| `background_tray_menu` | `id` | `{ rows: TrayMenuRow[] }` (empty: the app shows its own menu) |
| `background_tray_choose` | `id`, `row` | `true` |

No call carries a player name, a bus name, a path, a command or a URL. The host refuses a `play_pause` the player doesn't allow, and a `choose` for a row it did not send in the last menu for that item.

## 3. Which player (MPRIS)

`choose_player` (`desktop/shell-core/src/background.rs`):

- stopped players have no item;
- playing beats paused;
- among those, the player that started (or appeared) most recently wins, tracked by `Recency` (a player's number is renewed when it appears or goes from anything to playing, not by a pause);
- a tie goes to the lower bus name, so the choice never flickers.

The host reads each player's `PlaybackStatus`, `Metadata` (`xesam:title`, `xesam:artist`), `Identity`, `DesktopEntry`, `CanPlay`, `CanPause`, `CanGoNext`, `CanGoPrevious`, `CanRaise`. The app's display name and icon come from its desktop entry when it is installed, else `Identity`.

**Open <app>:** `Raise` when the player has `CanRaise`, else the installed app with its `DesktopEntry` is started (the same path the dock uses, `apps::launch`). Pikko Music (`desktop/apps/music-core/src/mpris.rs`) already serves MPRIS with `Identity`, `DesktopEntry` and the transport flags, so it needs no change; its `CanRaise` is false, so "Open Pikko Music" starts the app by its desktop entry.

## 4. Tray icons (SNI) and icons

- The shell serves `org.kde.StatusNotifierWatcher` when the name is free (`DoNotQueue`), else registers as a host with the existing watcher and follows its `RegisteredStatusNotifierItems`. If the other watcher leaves the bus, the shell connects again (and may become the watcher).
- An item registers as a bus name, `name/path`, or a path (libappindicator style, the caller's name is used). `split_registration` accepts only bus-name characters and `[A-Za-z0-9_]` path segments, at most 255 bytes.
- For each item: `Id`, `Title`, `Status`, `IconName`, `AttentionIconName`, `IconPixmap` (only when `IconName` is empty), `ToolTip`, `Menu`, `ItemIsMenu`. They are read again after any item or watcher signal, after a 200 ms settle.
- `Passive` items are not shown. `Active` and `NeedsAttention` are. A status word the shell doesn't know counts as `Active`: hiding an app for an unknown word would be a silent hide.
- **Icons.** A theme name (letters, digits, `- _ . +`, 64 bytes at most; never a path) is looked up in the icon theme and its PNG or SVG file (256 KiB at most, regular file) is served to the menu bar page at `pikko://shell/menubar/bgicon/<hash>.<ext>` through the host's dynamic asset hook, which already serves wallpaper slices. With no usable name, the best `IconPixmap` is drawn as a PNG: sides 1 to 64 px, exactly `w*h*4` bytes, not fully transparent, at most 8 pixmaps looked at, ARGB converted to RGBA with the `png` encoder. A served picture is kept only while the current view names it.
- **Click:** `Activate(0, 0)`. A menu-only item (`ItemIsMenu`), or one whose `Activate` fails, shows its menu instead.
- **Menu:** `AboutToShow(0)` then `GetLayout(0, -1, …)` on `com.canonical.dbusmenu`; rows are made by `menu_rows`. Choosing a row sends `Event(id, "clicked", 0, time)`. An item with no dbusmenu gets `ContextMenu(0, 0)` and the app draws its own.

## 5. Limits and security choices

Everything from a player or a tray app is outside data.

| limit | value |
|-------|-------|
| players looked at | 8 |
| tray items kept (watcher refuses registrations past twice that) | 16 |
| track title, artist line | 80 characters; one artist 40; 4 artists |
| app and item names | 40 characters |
| tooltip | 120 characters |
| menu rows | 64 (separators and headings count) |
| menu depth | 2 submenu levels shown; 4 read |
| menu label | 64 characters |
| layout nodes read | 256 |
| pixmap side | 64 px; 8 pixmaps looked at |
| theme icon file | 256 KiB |
| time one outside program gets to answer | 2 s (8 s for the page's call) |

- All texts go through `plain_text` (control, bidi and invisible characters out, cut with "…" by grapheme). Tooltips lose HTML tags and five entities. dbusmenu mnemonics (`_`) are removed; `__` is a real underscore.
- The page shows every text as a text node (Preact children, never `innerHTML`). Playwright tests assert that `<img onerror>` and `<script>` in a title create no element.
- The page never names an app. Ids are made by the host; `choose` is checked against the rows last sent; the bridge decoder rejects unknown fields and actions.
- Reads and calls to an outside program have a deadline and run concurrently, so a hung app delays only itself.
- A refusal is shown in the popover in the host's own words; nothing is swallowed.
- Known gap: the whole `IconPixmap` property is received before it is checked (the bus's own message limit bounds it). It is read only for items with no icon name. A bounded read would need a raw message read; deferred.

## 6. Overflow, keyboard and a11y

- **Room is measured in the page** (`BackgroundItems.tsx`): the bar's width, less the front app's name and menus (including what a long menu bar clips), less the other right-hand items. One slot is 34 px. At most 4 items are inline; if all of them don't fit, one slot becomes "»" and the rest are listed under it. At 1440 px the bar has room for 4; at narrower widths or with long app menus, fewer.
- **Needs-attention items stay in the bar** before the rest; "»" carries the dot and says "one needs attention" when a hidden item does.
- Every item is a `<button>` with an accessible name: "Music, playing: <title>", "Music, paused: <title>", "<Title>", "<Title>, needs attention", "N more background items". Menus use `role="menu"`, `menuitem`, `menuitemcheckbox` with `aria-checked`, `aria-disabled`, `separator`. A refusal is `role="alert"`.
- Keys: Tab through the bar's items; Left and Right between background items; Enter or Space clicks; Down, Menu or Shift+F10 opens the item's menu; in a popover Up, Down, Home, End move (Left and Right too in the player's controls), Escape or Tab close and return focus to the item.
- The popover is the component's own: it asks the host for room below the bar while open (`surface_request_height`, `surface_set_input_rects`) and gives it back.

**Seams for later phases.** `BackgroundView` is the one event: privacy dots (microphone, camera, screen) and a connected phone are more fields of it. In the host each kind is a service feeding `services/background.rs` and one more branch of its `handle`; in the page each kind is more `Entry` kinds in `BackgroundItems.tsx`, sharing overflow, keyboard and popover. Nothing for them is built.

## 7. Deferred

- Privacy dots and phone control (out of scope by the founder).
- `IconThemePath` from items, the legacy `org.ayatana.NotificationItem` interface, overlay icons, and `SecondaryActivate` (middle click).
- Submenus as fly-outs (they are headings with indented rows), and dbusmenu icons, shortcuts and `LayoutUpdated` while a menu is open (the menu is read each time it opens).
- A bounded read of `IconPixmap` (section 5).
- Showing more than one player.
- A session or rig test with a fake MPRIS player and a fake SNI item (see the PR for what ran instead).
