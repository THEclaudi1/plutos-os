# Pikko OS: complete desktop and system design

Status: approved by the founder · 30 November 2026

**Builds on:** [`2026-11-27-pikko-os-design.md`](2026-11-27-pikko-os-design.md) (called "the main design" below). The main design says *what* Pikko OS must do (its sections 3, 5, 7 and 8). This document says *how* the desktop and system are built, lists every screen, and splits the work into sub-projects that can each be planned on their own.

**Style guide:** the approved interface prototype (`prototype/interface/project/*.dc.html`) and `brand/README.md`:
- glass panels on the sunrise wallpaper;
- coral `#FF8A66` for the cloud and primary buttons, sky `#9FD3FF` for "on this device";
- ink `#0B1520`, peach `#FFE2BE`, mist `#EAF0F5`;
- Sora for headings, Inter for the interface, IBM Plex Mono for labels and numbers;
- the Ask-bubble logo.

The boards show only some screens. Every other screen in this document follows the same style.

Each decision is marked **founder decided** or **my call** (made here, with the reason). Section 13 lists them all.

---

## Part A: the foundation

## 1. Intent and why

Pikko OS is a complete operating system for everyday people: "you ask, the computer does it". Ubuntu 26.04 LTS stays underneath for the kernel, drivers, packages and security updates. Everything a person sees is Pikko, from the boot splash to the shutdown screen:

1. sign-in;
2. first-run setup;
3. the desktop with the AI in the dock;
4. Settings and the built-in apps;
5. updates and error screens;
6. the installer.

A person who never opens a terminal should never see anything that looks like GNOME or Ubuntu.

## 2. Founder decisions this design rests on

| Date | Decision |
|---|---|
| 27 Nov | Main design: Ubuntu LTS base, hybrid AI, AI in the dock, Apache-2.0, migration from Windows and Ubuntu |
| 29 Nov | Stack: **labwc (wlroots) compositor + Pikko's shell UI in web tech** through layer-shell web views. Rejected: restyled GNOME (≈ 1.2–1.5 GB idle) and our own compositor (months to stability) |
| 29 Nov | Memory: **≤ 1 GB** fresh boot to idle desktop on the 8 GB reference laptop (release-blocking); base system + compositor + shell ≤ 800 MB |
| 29 Nov | One shell process owns every shell surface |
| 30 Nov | **Pikko replaces Ubuntu's desktop.** It isn't a side-by-side login choice. Two delivery paths: a Pikko OS install image, and a conversion of an existing Ubuntu 26.04 install. Both are reversible |
| 30 Nov | The prototype is the **style guide**, not the full scope. Every screen of a complete OS is designed in that style |
| 30 Nov | **Linux computer control (main design 7.10) is built for the Pikko desktop itself, not GNOME.** It's a sub-project right after the shell core |
| 29 Nov (answers) | Maintain **`pikko-labwc`**: a patch set on Ubuntu's labwc, with patches offered upstream (6.3) |
| 29 Nov (answers) | After conversion, GNOME stays installed but unused for 30 days, then removal is offered (3.2) |
| 29 Nov (answers) | agentd's moved files show inside the Bin as "Moved by Pikko" (9.2.2) |
| 29 Nov (answers) | No command-bar extensions until they have a sandbox design (9.2.8) |
| 29 Nov (answers) | A solid tint instead of blur where panels sit over windows (9.2.11) |
| 29 Nov (answers) | **No Pikko server in v1.** Crash reports stay on the computer; "Send a report" opens a pre-filled GitHub issue the user reviews and submits; there is no anonymous hardware report; updates are phased with apt's `Phased-Update-Percentage`, without automatic pausing |
| 29 Nov (answers) | **Mac is out of scope for now.** Nothing here depends on the Mac |
| 30 Nov | **App Store sources:** Ubuntu archive + Snap Store + Flathub in one search, plus made and web apps. **snapd on demand:** installed with the first Snap app, not on every machine. The App Store stays in sub-project 7 |

## 3. What "Pikko replaces Ubuntu's desktop" means

### 3.1 Two ways to get Pikko OS (founder decided)

- **(a) Pikko OS install image.**
  - A bootable USB image built from Ubuntu 26.04 packages.
  - Boots into a live Pikko desktop to try, with a hardware check.
  - Then installs beside Windows, replaces it, or replaces another Linux (main design section 8).
- **(b) Convert an existing Ubuntu 26.04 install.**
  - On a computer already running Ubuntu 26.04, a guided "Make Pikko your desktop" step installs Pikko's packages and makes Pikko the only desktop.
  - The user's files, apps, accounts and settings stay.

### 3.2 What conversion changes and what it keeps (my call on the details)

| Area | After conversion |
|---|---|
| Kernel, drivers, apt, snap and Flatpak packages, firmware updates | **Kept.** Ubuntu keeps updating them |
| User accounts, passwords, home folders, files | **Kept, untouched** |
| Installed apps (Firefox, LibreOffice, GNOME apps like Text Editor) | **Kept** as ordinary apps; they open in Pikko |
| Wi-Fi networks, VPNs, printers, Bluetooth pairings | **Kept** (they live in system services, not in GNOME) |
| Keyring (saved passwords) | **Kept** (gnome-keyring keeps running; it's a service, not GNOME's interface) |
| Keyboard layout, text size, colour scheme, clock format, accessibility switches | **Kept and read** by Pikko from the same settings |
| Login screen (GDM) | **Disabled.** Pikko's greeter (on greetd) becomes the display manager |
| GNOME Shell session and the Ubuntu dock | **Hidden and never started.** The session entries are diverted, so they don't appear |
| GNOME first-run, update notifier, GNOME Software | **Not started** in Pikko. Pikko has its own |
| Boot splash and boot menu look | **Switched** to Pikko's theme. Ubuntu's stays installed |
| GNOME packages themselves | **Kept installed but unused** for 30 days, so going back works offline. After 30 days, Settings › Storage offers "Remove the old Ubuntu desktop (frees ~1.5 GB)", which asks first (founder decided) |
| `/etc/os-release` | **Unchanged** on converted machines (Ubuntu owns that file). About shows "Pikko OS 1.0 on Ubuntu 26.04 LTS". The install image (path a) has Pikko's own identity (section 14, risk 9) |

**How conversion works:**
- It is a package, `pikko-os`, plus a guided app, `pikko-convert`.
- Every change is a standard, reversible package operation: diversions, alternatives, enabling and disabling system units, and drop-ins.
- Each one is recorded in a conversion journal at `/var/lib/pikko/conversion.json`.
- Nothing in any home folder is touched.
- On btrfs, a snapshot is taken first.

### 3.3 Going back

**Three ways back:**
1. Settings › Updates & recovery › **Go back to the Ubuntu desktop**;
2. the boot menu's **Pikko recovery** entry;
3. `sudo pikko-convert --undo`.

**What it does:**
- replays the journal backwards;
- re-enables GDM;
- removes the diversions so the Ubuntu session appears again;
- restores Ubuntu's boot splash and boot menu look;
- restarts.

Pikko's packages stay installed until the user removes them, so changing their mind again is quick. Files and accounts are never involved in either direction.

### 3.4 While Pikko is being built
Until sub-project 6 ships conversion and the image, the desktop packages install as an extra **"Pikko (preview)"** session on Ubuntu's login screen, for builders and testers only. That's how sub-projects 1–5 are tried on a real Ubuntu 26.04 VM. It's a development path, not how users get Pikko.

## 4. Goals, non-goals, anti-goals

**Goals**
1. Every screen a person meets is Pikko's, in the prototype's style.
2. The ask bar is the front door everywhere. Every AI reply says where it ran and offers Undo when possible.
3. ≤ 1 GB idle on the 8 GB reference laptop (section 8).
4. Conversion and install are safe and reversible. No one loses files.
5. Fully usable by keyboard, with screen-reader labels everywhere.
6. Every sub-project is testable by builder agents in Docker, with a founder-present VM run at the end of each milestone.

**Non-goals**
- Our own kernel, drivers or package system.
- Our own login security stack: PAM, polkit, logind and the keyring stay Ubuntu's.
- Running Windows `.exe` programs (main design non-goal).
- Pixel specs in this document. Each sub-project's plan sets sizes against the boards.

**Anti-goals (failure even if it "works")**
- Any Pikko web code sees, stores or types a password or API key.
- The indicator shows blue while a request is going to the cloud.
- Conversion, install, update or rollback loses or changes a user's files.
- A shell surface loads anything from the internet.
- It looks like a web page: scroll bars, text selection on buttons, a browser right-click menu, a white flash on start.
- An ordinary app can see the screen or move the pointer the way Pikko's computer control can.

## 5. Constraints

### 5.1 Memory
≤ 1 GB idle (release gate); ≤ 800 MB for base system + compositor + shell. Section 8 says how.

### 5.2 Privacy
- Shell and built-in app pages come only from inside Pikko's packages. Fonts are shipped, never fetched.
- Notification text, window titles, file names and Wi-Fi names are shown as plain text. They are never passed to agentd unless the user asks about them.
  - **One exception:** Overview's "Sort my windows into spaces" sends window titles and app names to agentd's **local model only**, never the cloud. It has its own switch in Settings › AI & privacy (on by default, because it stays on the device; 9.2.9).
- **No Pikko server in v1 (founder decided).** Nothing reports home: no crash upload, no hardware report, no telemetry.
- Clipboard and notification history live in memory. Only pinned items are saved.
- The lock screen and greeter hide other apps' notification text by default.

### 5.3 Safety rules that bind every Pikko surface
From main design 5.2 and 7.10:
1. **Secrets never enter web code.** Every password, PIN or API-key box is a native GTK field drawn above the web view. The text goes straight to PAM, NetworkManager, polkit, the keyring or agentd. This covers greeter, lock, Wi-Fi, system prompts and the OpenRouter key.
2. **No free-form commands.** Pikko processes start programs only from fixed lists with fixed arguments, and apps only from their `.desktop` entries.
3. **Indicator honesty.** Only agentd's reports set the colour. It is neutral until agentd names the route, and "Assistant off" when agentd is down.
4. **Approval needs the user.** During a computer-control session, Pikko's own approval cards, secret prompts, lock screen and greeter ignore input and are blacked out in captures (9.2.17, 10.2).
5. **Locked means locked.** agentd itself limits asks while the session is locked.
6. **Asks-first stays asks-first.** There is no "always allow" outside Settings › AI & privacy, and "User only" can never be moved.
7. **Content is data.** Text from apps, pages or files never triggers an action.

## 6. Approaches considered

### 6.1 Desktop stack (founder decided)
labwc + web-tech shell (main design 5.1).

**Why labwc:** it's a small, mature stacking compositor. It leaves panels, docks, wallpaper and lock screens to separate programs through the layer-shell protocol. That's exactly the gap Pikko fills.

**What labwc supports:** layer-shell (with on-demand keyboard), ext-session-lock, wlr-output-management, foreign-toplevel, ext-idle-notify, screencopy and ext-image-copy-capture, ext-data-control, virtual pointer and keyboard, input-method-v2, xdg-decoration, ext-workspace, gamma control, security-context-v1, a magnifier, and lazy XWayland.

**What it lacks:** a command channel for other programs, background blur, rounded bottom window corners, and a way to report window positions and process ids.

### 6.2 Web view engine (my call: WebKitGTK 6 + gtk4-layer-shell, Rust host)
Package versions checked on packages.ubuntu.com for resolute, 29 Nov 2026.

| Option | In Ubuntu 26.04? | Layer-shell / lock | Memory | Verdict |
|---|---|---|---|---|
| **WebKitGTK 6.0 + gtk4-layer-shell** | `libwebkitgtk-6.0-4` 2.52.6 (main, security-updated); `libgtk4-layer-shell0` 1.3.0 (universe) | Yes; session lock since gtk4-layer-shell 1.1.0 | One shared web process for all shell views (≈ 100–150 MB) + network process (≈ 20 MB) | **Picked** |
| WPE WebKit | Not in resolute at all | We'd write the surface code | Slightly lower | Rejected: we'd build and patch WebKit |
| CEF / Chromium | Not packaged | Needs patches | ≈ 250 MB+ | Rejected: heaviest; we'd own security updates |
| Tauri / wry | Uses `libwebkit2gtk-4.1-0` (GTK3), same engine | Window model doesn't know layer-shell | Same or worse | Rejected: no gain |

**Why it wins:**
- Ubuntu ships its security fixes (it's in main).
- "Related views" share one web process.
- It covers panels and lock screens.
- It reports to screen readers through AT-SPI.
- Current Rust bindings exist: `gtk4` 0.11, `webkit6` 0.6, `gtk4-layer-shell` 0.9, `gtk4-session-lock` 0.5, `zbus` 6.

### 6.3 Compositor build: Ubuntu's labwc or Pikko's own (founder decided: Pikko's own)

| Option | For | Against |
|---|---|---|
| Ubuntu's `labwc` 0.9.3 as is | No maintenance | Can't support computer control (no window positions or process ids, can't tell Pikko's input from the user's), command-bar window actions, windows returning to a re-plugged monitor, or Orca's key commands |
| **`pikko-labwc`: Ubuntu 26.04's labwc 0.9.3 source package + a small patch set** | All of the above become possible; Ubuntu's packaging and wlroots 0.19 stay underneath; patches are offered upstream first | We rebuild it whenever Ubuntu updates its labwc, including security fixes |

Everything this design uses from stock labwc exists in 0.9.3: security-context-v1 blocking (since 0.8), ext-image-copy-capture and ext-data-control (0.9.0), ext-workspace, session lock, the magnifier, and `VirtualOutputAdd` for tests. Newer upstream features (labwc 0.20's `<privilegedInterfaces>`, window capture) aren't relied on.

**The patch set** (each one small; all private protocols are offered only to trusted clients, 7.7):
1. `pikko_toplevel_info_v1`: each window's position, size, screen, process id, stacking order and focus.
2. `pikko_input_activity_v1`: "the user pressed a key or moved the mouse", counting real hardware only, never virtual devices.
3. `pikko_shell_control_v1`: run a labwc action (snap, move to screen, show desktop) on a given window.
4. Window placement memory per monitor, so windows return when a monitor comes back.
5. The keyboard-monitor interface Orca needs (`org.freedesktop.a11y.KeyboardMonitor`), allowing only Orca.

Sub-project 1 starts on Ubuntu's labwc. `pikko-labwc` lands in sub-project 2, where computer control first needs it.

### 6.4 Sign-in (my call: greetd + Pikko greeter)

| Option | Verdict |
|---|---|
| Restyle GDM | Rejected: GDM runs GNOME Shell for its screen, which is heavy and can only be themed lightly |
| LightDM + web greeter | Rejected: X11-centred; its web greeters are unmaintained |
| **greetd (universe, 0.10.3) + `pikko-greeter`** on labwc in greeter mode | **Picked.** Tiny daemon; our greeter is the same tech as the lock screen and exits after sign-in, so it costs nothing once you're in |

### 6.5 Install image and installer (my call, with a spike)
- **Image:** Ubuntu's live-boot system `casper` (main) + signed `shim` and kernel, built in CI from a package list. Same packages as a converted machine.
- **Installer:** Calamares (universe, 3.3.14) branded with Pikko screens and custom modules for the progress journal and resume (main design 8.5). Ubuntu's own installer is the fallback if the spike shows Calamares can't do safe resizing and resume.

### 6.6 How surfaces are split (my call)

| Option | Verdict |
|---|---|
| One full-screen, see-through web view per screen | Rejected: full-screen buffers (8 MB per 1080p screen, 33 MB at 4K) and whole-screen repaints |
| **One small web view per component, all in one shared web process** | **Picked** for menu bar, dock, panels, banners, command bar, Overview |
| Native GTK for wallpaper and desktop icons, all secret fields, the terminal | **Picked**: cheapest, real file drag and drop, always accessible |

## 7. Shared architecture

### 7.1 Picture

```
 firmware ─► boot menu (GRUB, Pikko theme) ─► boot splash (Plymouth, Pikko theme)
                                                   │
 greetd ─► labwc (greeter mode) + pikko-greeter ───┘  sign in (PAM)
   │
   └─► Pikko session: pikko-session ─► pikko-labwc (compositor)
          ┌───────────────┬───────────────┬──────────────────┬─────────────────────┐
          │ layer-shell    │ session-lock   │ app windows       │ private protocols   │
          ▼               ▼               ▼                   ▼ (trusted socket)    │
   pikko-shell        pikko-lock      apps: pikko-app     pikko-input-helper        │
   (Rust, GTK4)       (when locked)   (Files, Settings…), (child of agentd, only    │
   native: wallpaper,                 Terminal (VTE),     during computer control)  │
   icons, secrets                     Firefox, Flatpaks…                            │
   web views (one web process):                                                     │
   menu bars · dock · panel · banners · command bar · Overview · Apps · CC bar      │
          │ typed bridge (per-surface permissions)                                  │
          ├── NDJSON ──► agentd (AI core, user service) ◄── fd 3 ── helper ─────────┘
          └── D-Bus ──► NetworkManager · BlueZ · UPower · logind · systemd · PackageKit ·
                        Flatpak · UDisks2 · CUPS · fwupd · snapper · notifications (ours) ·
                        portals (wlr + gtk) · gnome-keyring · AT-SPI
```

### 7.2 Processes

| Process | Started by | When it dies |
|---|---|---|
| greetd + pikko-greeter | systemd (display manager) | greetd restarts the greeter; the greeter exits after sign-in |
| pikko-labwc | `pikko-session` | Session ends; the greeter says "Your session stopped unexpectedly. Your files are safe." |
| pikko-shell | `pikko-shell.service` (user) | Restarted (3 per minute). Then the safe desktop (9.5.6) |
| pikko-lock | pikko-shell, on lock | The screen stays covered (ext-session-lock); the shell starts a new locker |
| agentd | existing user unit | Existing restart; the shell shows "Assistant off" meanwhile |
| pikko-input-helper | agentd, as a child over fd 3, only during computer control | Session stops |
| pikko-app (one per open built-in app) | the shell, in its own systemd scope | Crash card (9.5.5) |
| Portals, Xwayland | D-Bus activation / labwc, on demand | On demand |

### 7.3 Shell surfaces

| Surface | Made with | Layer | Where | Lifetime |
|---|---|---|---|---|
| Wallpaper + desktop icons | Native GTK | background | Every screen (icons on main) | Always |
| Menu bar | Web view | top, reserves 32 px | Every screen | Always |
| Dock + ask bar + reply card | Web view | top, reserves dock height | Main screen | Always |
| Panel (control centre *or* notification history) | Web view | overlay | Where opened | On open; freed 60 s after closing |
| Banners + OSD | Web view | overlay | Main screen | While showing |
| Command bar | Web view | overlay | Screen with the pointer | First open; kept 5 min |
| Overview, Apps grid | Web view | overlay, full screen | Where opened | On open |
| Computer-control bar | Web view | overlay, top | Every screen | During a session |
| Secret prompt | Native GTK | overlay | Focused screen | While shown |
| Lock screen | `pikko-lock` | session-lock | Every screen | While locked |

Menu bar and dock reserve their space, so maximised windows stop at their edges.

### 7.4 The bridge (shared by shell, greeter, lock and every built-in app; my call)

**UI code:**
- TypeScript + Preact, bundled with esbuild and **embedded in the binary**.
- Served from a `pikko://` scheme.
- One shared component library and design-token file implements the style guide.

**Loading rules:**
- CSP `default-src pikko:; connect-src 'none'`, no inline scripts.
- Navigation away is refused; other schemes are cancelled; no `file://`, no pop-ups, no developer tools in release builds.
- No WebGL or media in shell surfaces.
- Ephemeral storage.

**Calls:**
- One message handler with replies.
- Typed requests decoded into Rust enums (unknown fields rejected, 64 KB cap).
- TypeScript types generated from Rust (ts-rs).
- **Per-surface permission lists:** the dock may call `agent.*`; Files may touch only the home folder and drives; Notes only its own data folder.
- There is no call that runs a command, opens an arbitrary path or reaches the network.

**Events:** host → UI through WebKit's call-function API (arguments as data, never script strings).

**Text safety:** outside text goes in as text nodes only (a lint rule bans `innerHTML`).

### 7.5 Link to agentd
- **Socket:** `$XDG_RUNTIME_DIR/pikko/agentd.sock`, NDJSON. The request and response types move into a small shared crate, `core/pikko-ipc` (my call), used by agentd, the `pikko` command, the shell and apps.
- **Connections:** one short-lived connection per ask; one long-lived connection for events. If agentd is missing, the shell starts it through systemd.
- **Additions** (all optional fields or new message types; today's `pikko` command keeps working):

| Addition | Why |
|---|---|
| `where: device \| cloud` on replies | Truthful reply tags |
| `ask { stream: true }` → `working { where }` | Live blue/coral indicator |
| `subscribe` → `cloud_use`, `device_only`, `changed` events | The indicator reflects cloud use from any client |
| `status` (protocol version, device-only, cloud configured, safe mode) | Control centre, Settings, version check |
| `change_id` on `done`; `undo { change_id }` | An old Undo button can't undo a newer change |
| `approve_label` on `needs_approval` | Buttons like "Free up 22 GB" |
| Locked mode from logind `LockedHint` | Lock-screen safe set, enforced by agentd whoever asks |
| `set_cloud_key` from a native field | First-run and Settings store the OpenRouter key without web code |
| MPRIS tools (play, pause, next) | The first lock-screen safe-set tools |

### 7.6 System services (D-Bus through `zbus`)

| Need | Service |
|---|---|
| Network | NetworkManager. The shell is also its **secret agent**, so passwords use Pikko's native prompt |
| Bluetooth | BlueZ. The shell is the pairing agent from sub-project 4 |
| Battery | UPower |
| Brightness, lock, sleep, power, lid, inhibitors, `LockedHint` | logind |
| App launching | GIO app info + systemd transient scopes (apps survive a shell restart) |
| Notifications | We own `org.freedesktop.Notifications` |
| Sound | PipeWire: `wpctl` (fixed arguments) to change, `pipewire-rs` to watch |
| Drives | UDisks2 |
| Printers | CUPS |
| Apps and updates | PackageKit, Flatpak (libflatpak), fwupd |
| Snapshots | snapper (btrfs installs) |
| Shell actions from keybinds | We own `org.pikkoos.Shell` |
| Settings | GSettings `org.pikkoos.*` schemas (dconf), so Settings, agentd and the shell see changes at once |

### 7.7 Who may use the powerful Wayland protocols (my call)
Screen capture, virtual input, the clipboard watcher, output control and Pikko's private protocols must be available to Pikko's trusted processes only, never to ordinary apps.

**How:**
1. **Apps get a restricted socket.** At session start, `pikko-session-start` creates a security-context-v1 socket (sandbox engine `org.pikkoos.session`) and exports *it* as `WAYLAND_DISPLAY` to systemd, D-Bus activation and every app. labwc blocks every privileged protocol for clients on a security-context socket (labwc ≥ 0.8). Flatpak apps get their own security contexts and are blocked the same way.
2. **Trusted processes get the real socket.** pikko-labwc listens on a socket in a private `0700` folder (`$XDG_RUNTIME_DIR/pikko-wl/`; a small patch to choose the path). Its path is given only to `pikko-shell.service`, `pikko-lock`, `xdg-desktop-portal-wlr.service` (through a unit drop-in, so app screen sharing still works through the portal's consent dialog) and agentd. agentd passes it only to the `pikko-input-helper` child it starts.
3. **Private protocols** (`pikko_*`, 6.3) are advertised only on the real socket.
4. **Double-check:** the shell's computer-control D-Bus interface accepts only a caller whose executable is `pikko-input-helper` and whose parent is `agentd`. This is the same rule the Ubuntu GNOME addendum used.

**Honest limit:** on Linux, any program running as the same user could still go looking for that folder. This boundary stops ordinary and sandboxed apps, not malware already running as the user.

### 7.8 Built-in apps share one host (my call)
- **`pikko-app`:** a small Rust + GTK4 + WebKitGTK host, one process per app.
  - Each app is a UI bundle plus a Rust "backend" module with that app's permission list.
  - Hidden apps release their web process after 2 minutes and keep their state (main design 5.7: ≈ 0 when hidden).
- **The Terminal is native GTK4 + VTE** (`libvte-2.91-gtk4-0`, main) to meet ≤ 30 MB per window (main design 7.9.1).
- **Wrapped apps:**
  - Browser: Firefox. On the install image it's the deb from Mozilla's apt repository, so the image needs no snapd. Converted machines keep whatever they have.
  - Heavy office editing: OnlyOffice (not in Ubuntu's archive; Flatpak).
- **Generated apps** (main design 5.4) run in the same host with the capability API and no network unless granted. That runtime is owned by agentd's phase-2 work and plugs in here.

## 8. Memory plan

**At rest after sign-in** (proportional memory; estimates to be replaced by sub-project 1's measurements):

| Part | Target |
|---|---|
| pikko-labwc | ≤ 40 MB |
| pikko-shell host (GTK4, wallpaper, icons, D-Bus, Wayland worker) | ≤ 70 MB |
| WebKit web process for all shell surfaces | ≤ 130 MB |
| WebKit network process | ≤ 20 MB |
| Greeter | 0 (exits at sign-in) |
| Lock, command bar, panels, Overview, portals, Xwayland, helper | 0 at rest |
| **Shell + compositor** | **≤ 260 MB** |
| agentd | ≤ 60 MB idle (main design 5.7) |
| Kernel, systemd, NetworkManager, PipeWire, keyring, CUPS and the rest of the base | ≈ 450–550 MB on the install image |

**How we keep it there:**
- one host process and one web process for the whole shell;
- native wallpaper and icons;
- wallpaper blur done once and downscaled 8×;
- everything else is created only when opened;
- WebKit with no disk cache, a document-viewer cache model, and memory-pressure limits (release caches above 150 MB);
- no GNOME Shell, no GNOME settings daemons, no GNOME autostarts, no file indexer, no snapd on the install image;
- zram and systemd-oomd on (main design 5.7).

**How we measure:**
- `pikko-mem` sums every process in the session and prints plain words.
- Docker CI gates shell + compositor at **≤ 300 MB** from sub-project 1.
- The whole-system **≤ 1 GB** gate runs on the reference laptop from sub-project 6, when the install image exists.
- Converted machines are measured and reported, not gated: leftover Ubuntu system services are outside our control until GNOME is removed.

---

## Part B: every screen

Each entry: **shows** (what's on it), **does** (what it lets you do), **how** (made with), **sub-project** (section 10). "Board" names the prototype board it follows. Entries without a board follow the style guide.

### 9.1 Starting up and signing in

**9.1.1 Boot menu** (main design 8.6)
- **Shows:** Pikko OS and any other system (Windows, another Linux), with the last choice remembered and a short timeout.
- **Does:**
  - "Pikko recovery" entry (9.5.7);
  - fallback to the last good snapshot on btrfs installs;
  - one-time "restart into Windows" (UEFI BootNext or `grub-reboot`).
- **How:** a GRUB theme; `grub-btrfs` entries for snapshots. **Sub-project:** 3 (theme), 6 (snapshots, Windows restart).

**9.1.2 Boot splash and shutdown splash**
- **Shows:** the Ask-bubble mark on ink with a gentle spark pulse. Status in plain words only when it's slow ("Checking your disk, this can take a minute", "Finishing an update"). Disk-encryption password box.
- **How:** a Plymouth script theme (`plymouth` in main). The encryption password is Plymouth's own native prompt. **Sub-project:** 3.

**9.1.3 Greeter (sign-in screen)**
- **Shows:**
  - wallpaper, time and date;
  - each user's picture and name (one-user machines go straight to the password);
  - Wi-Fi and battery status;
  - an accessibility button (screen reader, bigger text, high contrast, on-screen keyboard later, keyboard layout);
  - Sleep, Restart, Shut down.
- **Does:**
  - Sign-in through PAM, with a native password field.
  - "Forgot your password?" shows plain steps; there's no back door.
  - After a crash it says "Your last session stopped unexpectedly. Your files are safe."
  - No AI here: agentd runs per user, after sign-in.
- **How:** `pikko-greeter` (GTK4 + web view + native field) under labwc in greeter mode, started by greetd as its own system user with state in `/var/lib/pikko-greeter`. **Sub-project:** 3.

**9.1.4 First-run setup** (my call on the split)
- **Who creates the account:**
  - On install-image machines, the **installer** creates it (Calamares users module: name, picture, password, language, keyboard, Wi-Fi, time zone; 9.6.3).
  - Converted Ubuntu installs keep their accounts.
- **First-run runs at each user's first Pikko sign-in, inside their own session**, for per-user steps only:
  1. **where the AI may run** ("This device only" / "Device + cloud");
  2. OpenRouter key (optional, native field, stored through agentd in that user's keyring, with a spending cap);
  3. local model download (size and time shown; can wait for Wi-Fi);
  4. privacy (location for weather and time zone; a note that crash reports stay on this computer);
  5. bring things over (the Windows assistant's bundle or another drive, imported into this user's home);
  6. a 30-second tour of the ask bar ("Try: make the text bigger").
- **Does:** every step can be skipped. It runs once per user, including once on converted machines.
- **How:** a `pikko-app` shown full screen before the desktop appears. **Sub-project:** 3.

**9.1.5 Lock screen** (board: Lock)
- **Shows:** big time and date; "While you slept" cards from Pikko itself (updates, unfinished made things, weather when available); the ask box; the native password field. Other apps' notification text is hidden; a count shows instead.
- **Does:**
  - Unlock through PAM.
  - **Ask without unlocking**, limited by agentd to the board's safe set: alarms, timers, weather, music. Music arrives first; the others say "I can do that after you unlock" until agentd has those tools.
  - No cloud while locked (my call).
  - No approval cards while locked.
  - "Look at the camera to unlock" comes with face sign-in (main design 7.4, phase 3).
- **How:**
  - `pikko-lock`: a separate process using gtk4-session-lock, a web view and a native field.
  - **Idle:** the shell's own manager (ext-idle-notify). Screen off after 5 min on battery or 10 min on power; lock 1 min later. Lock before sleep through a logind delay inhibitor; Super+L.
  - Sub-project 1 uses `swaylock` with Pikko colours as a stopgap.
- **Sub-project:** 3.

**9.1.6 Switch user and guest** (main design 7.4)
- **Shows:** a "Switch user" item in the Pikko menu, and a "Guest" tile on the greeter.
- **Does:** fast switching keeps the first session running. Guest sessions are wiped at sign-out.
- **How:** greetd sessions plus logind. **Sub-project:** 3 (switching); guest and kids profiles later (phase 3 of the main design).

### 9.2 The desktop

**9.2.1 Wallpaper and desktop icons** (board: Main)
- **Shows:** the wallpaper set (sunrise default; Dawn, Night, Monsoon…), per screen. Icons for Home, Downloads, quick items (pinned files and made things), Wallpaper, Bin, and up to 24 files from `~/Desktop` (people from Windows keep files there).
- **Does:** open, drag, drop onto the Bin. **Wallpaper** opens a picker.
- **How:** native GTK background surface. The host also makes blurred wallpaper slices for the menu bar and dock glass. **Sub-project:** 1 (own photos, slideshow and time-of-day in 4).

**9.2.2 Bin** (board: Main)
- **Shows:** "Bin (12)"; a window listing items with Restore; "Empty bin" with "Delete 12 items forever? Snapshots don't cover the bin, so this can't be undone."
- **Does:**
  - Uses the shared freedesktop trash, including drives while mounted.
  - Auto-deletes after 30 days, only for items binned after Pikko was first started (my call: never purges what the user binned under Ubuntu).
  - Files that "free up space" moved to agentd's own recoverable area show in the Bin window as a section "**Moved by Pikko**: undo works for 7 days", with Put back (through agentd's undo). They stay in agentd's area, so undo keeps working (founder decided).
- **How:** shell window in sub-project 1; it moves into Files in sub-project 5. **Sub-project:** 1.

**9.2.3 Menu bar** (boards: Main, Screens)
- **Shows**, on every screen:
  - the Pikko mark, which opens a menu: About, Settings, Switch user, Lock, Log out, Restart, Shut down;
  - the front app's name;
  - **Ask to change**;
  - on the right: AI indicator, Wi-Fi, battery %, clock, control-centre button.
- **AI indicator states (my call):**
  - dim sky "AI on device";
  - half sky, half coral "AI: device + cloud";
  - pulsing sky "Working on this device";
  - pulsing coral "Using the cloud" (held 3 s after it ends);
  - grey "Thinking…" before the route is known;
  - hollow "Assistant off".
- **Also:** a "screen is being looked at or shared" dot whenever capture is active (main design 7.10.5).
- **Does:** the clock opens notification history.
- **App menus:** real app menus can't be shown for most Wayland apps (there's no common protocol). Built-in apps publish theirs to the menu bar over `org.pikkoos.AppMenu` (sub-project 5).
- **How:** web view. **Sub-project:** 1.

**9.2.4 Dock and ask bar** (board: Main)
- **Shows:**
  1. ask bar with suggestion chips;
  2. microphone;
  3. pinned apps;
  4. running apps (dot under each);
  5. All apps;
  6. Overview (from sub-project 4).
- **Does:**
  - A Super tap focuses the ask bar from anywhere.
  - Click raises an app; click again minimises it.
  - The microphone says "Voice is coming soon" until agentd has on-device voice (main design 5.3).
- **How:** web view; foreign-toplevel for running apps. Running apps are matched to `.desktop` files by `app_id`. Pinned apps live in GSettings. **Sub-project:** 1.

**9.2.5 Reply and approval cards** (boards: Main, Control)
- **Shows:** cards growing above the ask bar.
  - **Working:** "Working on this device…" or "…in the cloud".
  - **Done:** the message, a where-tag, **Undo**, **Close**.
  - **Needs your OK:** summary, the exact list of what changes, what wasn't run, [approve label] / **Not now**.
  - **Refused / error:** the plain-words message, plus **Try again** for errors.
- **Does:** Undo uses `change_id`. "Let me pick" (partial approval) waits for agentd support.
- **How:** part of the dock surface. **Sub-project:** 1.

**9.2.6 Control centre** (board: Control)
- **Shows:**
  - tiles: Wi-Fi, Bluetooth, Focus, Night light;
  - sliders: brightness, sound (with output choice);
  - "Where the AI may run" with the board's explanation;
  - "What the AI does without asking" (read-only tier summary, edited in Settings).
- **Does:**
  - Sliders act directly (the user is acting, so it isn't an AI change); asks go through agentd.
  - Wi-Fi join uses the native secret prompt.
  - Night light uses gamma control inside the host.
- **How:** panel web view. **Sub-project:** 1.

**9.2.7 Notifications** (boards: Main, Updates)
- **Shows:** banners top right (max 3); history grouped by app; a volume and brightness OSD.
- **Does:**
  - Actions; Focus holds banners.
  - Banners are also held while presenting, while locked and during computer control.
  - "Clear all"; history is kept in memory only.
- **How:** we implement the freedesktop notification spec in the shell. **Sub-project:** 1 (per-app control and quiet hours in 4).

**9.2.8 Command bar** (board: Launcher; main design 7.7.1)
- **Shows:** search field; modes All, Clipboard, Snippets, Windows; a detail pane; an Actions menu (Open, Open with, Copy path, Pin to dock).
- **Does:**
  - **All:** apps ranked by use; files (recent files + a bounded name search, no background indexer); settings; system commands (Restart, Shut down and Empty Bin ask first); calculator with units, dates, time zones, and currency from agentd's last rates.
  - **Clipboard:** 50 items in memory, pins saved; never stores items marked secret by password managers.
  - **Snippets:** create, search, paste.
  - **Windows:** switch, maximise, minimise, close. With `pikko-labwc`: halves, thirds, centre, next screen.
  - **Asking:** not here. The dock's Ask field is the one place to ask (Super, or the menu bar's magnifier, puts the keyboard there); this bar only searches.
- **Not until a sandbox design exists:** extensions (founder decided).
- **Later:** text expansion in any app (needs an input-method design that doesn't clash with Tamil input), colour picker, screenshot search, AI commands on selected text, calendar, floating notes, focus sessions, hotkeys and aliases.
- **How:** overlay web view, Super+Space. **Sub-project:** 1 (window actions in 2).

**9.2.9 Overview: spaces and going back in time** (board: Overview)
- **Shows:**
  - "Your spaces", sorted by the AI from what you're doing (Bakery, Home money, Kids), with window thumbnails;
  - a "Go back in time" strip of snapshots ("10:44 Moved to Home-5G", "11:03 Freed 22 GB").
- **Does:**
  - Drag windows between spaces; click to go.
  - The AI's grouping is a suggestion the user can rename or undo. Only window titles and app names are used, treated as data, and **only the local model** sees them, never the cloud (my call; the one exception to 5.2's titles rule).
  - Settings › AI & privacy › "Sort my windows into spaces" turns it off. It's on by default because it never leaves the device.
  - Pick a snapshot to restore, which asks first.
- **How:** full-screen overlay web view; ext-workspace for spaces; thumbnails from capture through the trusted socket; timeline from agentd history + snapper. **Sub-project:** 4.

**9.2.10 Apps grid** (board: Apps)
- **Shows:** Built in, Made for you, Pinned from the web; "Describe an app to make".
- **Does:**
  - Open, pin, remove (asks first).
  - Making an app goes to agentd (phase 2).
  - "Get more apps" opens the App store (9.4.10).
- **How:** overlay web view. **Sub-project:** 4.

**9.2.11 App windows and title bars**
- **Shows:** the Pikko labwc theme:
  - 40 px dark-glass title bar, Inter title, minimise/maximise/close;
  - rounded top corners and drop shadows;
  - Alt+Tab switcher in the same style.
- **Does:** snap by keyboard and screen edges; show desktop (Super+D in labwc; our own keys in 9.2.14).
- **Limits:**
  - GTK4/libadwaita apps draw their own title bars. They follow colour scheme and accent but won't match exactly. Pikko's built-in apps do match.
  - No blur behind windows; bottom corners stay square. Panels and the command bar over windows use a solid tint (≈ 88% opacity) instead of blur (founder decided).
- **How:** server-side decorations (my call). **Sub-project:** 1.

**9.2.12 Multiple screens** (board: Screens; main design 7.6.1)
- **Shows:**
  - a first-plug card: "Extend, mirror or use only the monitor?";
  - "Make monitor the main display";
  - "Monitor is on the left/right";
  - an unplug toast "3 windows moved to the laptop screen".
- **Does:**
  - Extend by default; remembers per monitor (make, model, serial) in `~/.config/pikko/displays.json`.
  - The main display holds the dock; every screen has a menu bar.
  - Per-screen wallpaper and scale (suggested from physical size).
  - Mirror shows the main screen on the other one (with `wl-mirror`, only while mirroring).
  - Present = extend + hold notifications (presenter view belongs to Slides).
  - Lid closed with a monitor and power keeps working.
  - Windows return to a re-plugged monitor with `pikko-labwc`.
- **How:** wlr-output-management from the host, with profiles like kanshi but no kanshi process. **Sub-project:** 1 (window return in 2).

**9.2.13 Screenshots and recording** (main design 7.7)
- **Shows:** Print saves the whole screen and notifies. Shift+Print opens a small bar: area, window, screen, record.
- **How:**
  - Our own capture through the trusted socket.
  - Recording saves to `~/Videos`. The "screen is being looked at" dot is on while recording.
  - Apps use the portal (xdg-desktop-portal-wlr, with a Pikko-styled picker).
- **Sub-project:** 1 (Print), 4 (bar, recording, picker).

**9.2.14 Keyboard shortcuts**

| Keys | Does |
|---|---|
| Super (tap) | Focus the ask bar |
| Super+Space | Command bar |
| Super+C / Super+N | Control centre / notification history |
| Super+Tab | Overview (sub-project 4) |
| Super+L | Lock |
| Super+M / Super+D | Keyboard focus into the menu bar / dock |
| Super+E | Home folder |
| Super+Left/Right/Up | Snap half / maximise |
| Super+Shift+Left/Right | Move window to the other screen |
| Super+H | Minimise |
| Alt+Tab, Alt+F4 | Switch windows, close |
| Ctrl+Alt+T | Terminal |
| Super+Plus/Minus | Magnifier |
| Print, Shift+Print | Screenshot, screenshot bar |
| Media, volume, brightness keys | Change and show the OSD |
| Esc | Close the open panel, card or bar |

All of these are editable in Settings › Keyboard (sub-project 4).

**9.2.15 System prompts (passwords and permissions)**
- **Shows:** one native card style for:
  - Wi-Fi passwords;
  - "An app wants to make a system change" (polkit), with the app's name;
  - keyring unlock;
  - Bluetooth pairing codes.
- **How:**
  - Native GTK in the shell, as NetworkManager secret agent and polkit agent (`libpolkit-agent-1`, main). polkit's own helper checks the password.
  - Sub-project 1 uses `lxpolkit` as a stopgap.
- **Sub-project:** 1 (Wi-Fi), 3 (polkit, keyring), 4 (Bluetooth pairing).

**9.2.16 Accessibility across the desktop**

| Need | Level |
|---|---|
| Keyboard | Every surface reachable and usable; arrow keys in lists; Esc closes; focus returns to where it was |
| Focus rings | 2 px sky outline on `:focus-visible` (prototype style) |
| Screen-reader labels | Name and role on every control; live regions for reply cards and banners |
| Text size, reduced motion, high contrast | Followed everywhere; high-contrast stylesheet |
| Magnifier | labwc built-in |
| **Orca** | **Basic** until `pikko-labwc` adds the keyboard monitor: Orca reads focus and labels, but its own key commands don't work. **Full** after sub-project 2's patch |
| Sticky keys, on-screen keyboard | Sub-project 4 (sticky keys needs a labwc patch; on-screen keyboard through input-method-v2) |

**9.2.17 Computer-control bar** (main design 7.10.3)
- **Shows:** on every screen, at the top: "Pikko is using your computer", the current step, **Pause/Resume**, **Stop**.
- **Does:**
  - Any real key or mouse use pauses within 100 ms.
  - While paused, the bar takes keyboard focus; Esc there stops. So Esc twice = pause, then stop.
  - While a session runs:
    - banners are held;
    - approval cards, secret prompts, lock and greeter ignore input and are blacked out in captures;
    - the bar itself is reported as never-show.
- **How:** shell overlay web view, driven by the helper over D-Bus (10.2). **Sub-project:** 2.

### 9.3 Settings (one app; covers every area of main design section 7)

An "Ask Settings" box sits at the top of every page (board: Updates). Every page can also be changed by asking. **Sub-project:** 4, except Updates & recovery (pages in 4, update machinery in 6).

| Page | Shows and does | Backed by |
|---|---|---|
| Wi-Fi & network | Networks, wired, hotspot, VPN, proxy, metered | NetworkManager |
| Bluetooth | Pair, connect, forget | BlueZ (shell pairing agent) |
| Displays | Arrange by dragging, main display, scale, resolution, refresh, night light schedule | Output profiles (9.2.12) |
| Sound | Output and input, per-app volume, mic test, alert sounds | PipeWire |
| Power & battery | Battery saver, sleep timers, lid, battery health, "restart into Windows" | logind, UPower, power-profiles-daemon |
| Printers & scanners | Found printers, ink levels, A4 default, add by model, scan to PDF | CUPS, Printer Applications, sane-airscan (main design 7.6.2) |
| Appearance | Wallpaper (own photos, slideshow, time of day), light/dark/auto, accent, text size, fonts, desktop icons, dock position and auto-hide, lock-screen options, sounds, cursor, theme packs | GSettings |
| Notifications & Focus | Per-app control, quiet hours, banners on lock screen | Shell |
| AI & privacy | Where the AI may run; OpenRouter key (native field), models per job, spending cap and this month's spend; tiers (move between Just does it / Asks first / Off; never User only); memory page; tone; how proactive; name and voice; **computer control** switch (off by default; "asked once" per main design 7.10.7) and the never-show apps list; per-folder cloud consent; "Sort my windows into spaces" (local model only, 9.2.9); privacy dashboard | agentd |
| Accounts & family | Users, picture, password, sign-in methods; kids profiles, guest, parental controls (later phases) | AccountsService, PAM |
| Language & region | Languages, keyboard layouts, **input methods** (Tamil, Hindi through fcitx5), formats (₹, lakh/crore) | locale, fcitx5 |
| Accessibility | Screen reader, magnifier, high contrast, bigger text and pointer, reduced motion, captions, sticky keys, keyboard control | GSettings, labwc |
| Keyboard, mouse & touchpad | Shortcuts editor, speeds, gestures | labwc config overrides in `~/.config/pikko/labwc/` |
| Apps | Default apps, startup apps, app permissions (Flatpak portals), made apps | GIO, Flatpak |
| Storage & Bin | Space used in plain words, clean-up via agentd, Bin options, remove old Ubuntu desktop (3.2) | UDisks2, agentd |
| Updates & recovery | Board: Updates. Mode (Automatic / Tell me first / Manual), overnight window, history with "go back to before this update", major upgrades, go back to the Ubuntu desktop (converted machines) | Sub-project 6 machinery |
| Backup | Schedule to USB or network folder, restore (later phase) | |
| Security | Firewall (on), disk encryption status, Secure Boot status | ufw, cryptsetup |
| Date & time | Automatic, time zone, 12/24 h | timedated |
| About | "Pikko OS 1.0 on Ubuntu 26.04 LTS", memory in plain words ("Browser is using most of your memory"), hardware | `pikko-mem` |
| For developers | "Show me how" switch, SSH, developer tools by asking | agentd |

### 9.4 Built-in apps

Board names in brackets. "Web" means a `pikko-app` with a web UI; "native" means GTK4.

| App | Shows and does | How | Sub-project |
|---|---|---|---|
| **Files** [AppFiles] | Sidebar, smart folders, preview, drives and USB, network folders, Bin, "find the school receipt from November" through agentd | Web + Rust backend (GIO, UDisks2) | 5 |
| **Terminal** [AppTerminal] | Tabs, splits, profiles, shell integration, `#` asks (suggests only, never runs), danger warnings, ≤ 30 MB per window | Native GTK4 + VTE | 5 |
| **Calculator** [AppCalculator] | Standard, scientific, convert | Web | 5 |
| **Notes** [AppNotes] | Checklists, summarise, saved automatically | Web | 5 |
| **Text and PDF viewer** | Open any text or PDF quickly | Web (pdf.js in the app's own web process) | 5 |
| **Browser** [AppBrowser] | Firefox with Pikko's theme; page summary and tracker shield through a Firefox extension that talks to agentd | Firefox + extension | 7 |
| **Docs, Sheets, Slides** [AppDocs, AppSheets, AppSlides] | Generated documents with Office export (main design 5.4); OnlyOffice for heavy editing | Web on agentd phase 2 + OnlyOffice Flatpak | 7 |
| **Photos** [AppPhotos] | Library by place, viewer, edits on the device | Web | 7 |
| **Music** [AppMusic] | Mixes, now playing (MPRIS) | Web | 7 |
| **Camera** [AppCamera] | Photo, video, scan, call | Web + PipeWire camera portal | 7 |
| **Messages** [AppMessages] | "AI drafts, you send" | Its own design first (which networks, phone link) | 7 |
| **App store** | **One search across Ubuntu's archive (apt, via PackageKit + AppStream), the Snap Store (via snapd's API) and Flathub (libflatpak)**, plus made apps and pinned web apps. Each app shows its source; when an app exists in several, the best-maintained one is the default and the others are offered. **snapd is installed only when someone installs their first Snap app** ("This app needs the Snap service" step, asks first). Installs ask first through agentd (`apps.install`) | Web + PackageKit + snapd REST + libflatpak | 7 |
| **Hardware check** | 9.6.2 | Web | 6 |

### 9.5 System moments: updates, power and when things go wrong

**9.5.1 Updates** (board: Updates; main design 8.7)
- **Install image:**
  - snapshot first;
  - apply into a new snapshot while the running system stays untouched;
  - switch on the next start;
  - automatic fallback to the last good snapshot if that start fails.
- **Converted ext4 machines:** apt with package-history rollback (main design 5.2's smaller-scope undo). Settings says plainly which kind of safety this machine has.
- **Phased roll-out:** Pikko's packages set apt's `Phased-Update-Percentage`, so new versions reach a growing share of machines over days. There is **no automatic pausing on failure reports**, because there is no server to collect them (founder decided; this changes main design 8.7). We stop a bad roll-out by publishing a fixed version.
- **Sub-project:** 6.

**9.5.2 Restart toast** (board: Updates)
- **Shows:** "Restart to finish updating": Tonight at 1 AM / Now / Remind me.
- **Does:** never forces a restart. "Tonight" runs only when idle and on power.
- **Sub-project:** 1 (shows it), 6 (scheduling).

**9.5.3 Shut down, restart, log out** (board: Updates)
1. Each window is asked to close; apps show their own save dialogs.
2. After 10 s, a list of apps still open, with **Shut down anyway** / **Cancel**.
3. "Update and shut down" when an update is ready.
4. Inhibitors shown in plain words ("Firefox is downloading").

**Sub-project:** 1.

**9.5.4 After a power cut or failed update** (board: Updates)
- "Your computer lost power. Everything is fine." It lists reopened apps and recovered drafts.
- "Last night's update didn't finish… you're on the previous version. I'll try again tonight."
- **Sub-project:** 6 (update note), 5 (draft recovery in built-in apps). Session restore comes later; it needs app cooperation.

**9.5.5 An app crashed**
- **Shows:** a notification "Photos closed unexpectedly", with Reopen and "Send a report".
- **Does:**
  - The crash report stays on this computer (founder decided: no Pikko server).
  - "Send a report" opens a pre-filled GitHub issue in the browser: app, version, what happened and a short trace, with no file contents or personal paths. The user reads it, edits it and submits it themselves.
- **How:** systemd-coredump events, read by the shell. **Sub-project:** 4.

**9.5.6 The desktop itself keeps stopping (safe desktop)**
- **Shows:** after 3 shell crashes in a minute, a native card: "Pikko's desktop keeps stopping. Your apps and files are safe." with Try again / Open Terminal / Log out / Go back to the Ubuntu desktop (converted machines).
- labwc's own right-click menu always offers Terminal and Log out.
- **Sub-project:** 1.

**9.5.7 Recovery** (main design 7.8)
- **Shows:** the boot menu's "Pikko recovery": a simple full-screen menu.
- **Does:** Go back to yesterday (snapshots), Repair packages, Reset Pikko's settings (files kept), Go back to the Ubuntu desktop, Open a terminal.
- **Sub-project:** 6.

**9.5.8 Running low**
- **Memory:** systemd-oomd stopped something → "Firefox was using most of your memory, so I closed one tab group. Reopen?"
- **Disk nearly full** → a card with "Free up space" (agentd, asks first).
- **Sub-project:** 4.

**9.5.9 Assistant off**
- The indicator shows hollow. The dock card says "Pikko's assistant isn't running", with **Start it**.
- If agentd's safe mode is on, it shows its message with **Check my settings**.
- **Sub-project:** 1.

### 9.6 Installing, migrating and converting (main design section 8)

**9.6.1 Try mode (live USB)**
- **Shows:** the full Pikko desktop with a top note "Trying Pikko OS. Nothing on this computer is touched." and an "Install" item in the dock.
- **Sub-project:** 6.

**9.6.2 Hardware check**
- **Shows:** each part with "works", "works after a fix we'll apply" or "won't work yet", in plain words: CPU, memory, storage, Wi-Fi, Bluetooth, sound, camera, touchpad, displays, graphics (NVIDIA), sleep and wake, fingerprint, printers on the network, Secure Boot, firmware updates.
- **Does:** results stay on the computer. There's no hardware report, so main design 8.2's public "works on this laptop" list waits until there's a server (founder decided). "Save results" writes a text file the user can share themselves.
- **Sub-project:** 6.

**9.6.3 Installer**
- **Shows:**
  - Try / Install beside (recommended, with a split slider) / Replace (type the disk's name to enable) / Advanced;
  - live progress with stages;
  - Resume after interruption;
  - every hard case from main design 8.5 as its own plain-words screen: on battery, BitLocker, Intel RST, disk errors, stick pulled out.
- **Does:**
  - The safe order from main design 8.5: read-only checks → resize → copy with a progress journal → bootloader last, never removing Windows Boot Manager.
  - Creates the account (Calamares users module) with language, keyboard, Wi-Fi and time zone. The per-user AI steps run later in first-run (9.1.4).
- **How:** Calamares with Pikko branding and custom modules (6.5). **Sub-project:** 6.

**9.6.4 Windows migration assistant** (main design 8.3)
- **Shows:** check the PC → back up → pick what to bring → make the USB stick, in Pikko's style on Windows.
- **How:** a small Windows app (Rust + the system's WebView2 through `wry`, reusing Pikko's UI components; my call). **Sub-project:** 6.

**9.6.5 Make USB tool** (Linux; on Windows it's part of the migration assistant): pick image → verify → pick stick → warning → write. **Sub-project:** 6.

**9.6.6 First boot import**
- Files from the migration bundle copy in the background with progress; the computer is usable meanwhile.
- Printers and Wi-Fi are set up.
- A list of Windows programs is mapped to built-in, Flatpak or web apps.
- **Sub-project:** 6.

**9.6.7 "Make Pikko your desktop" (Ubuntu conversion)**
- **Shows**, inside the Ubuntu GNOME session:
  1. what changes and what stays (the 3.2 table in plain words);
  2. checks (Ubuntu 26.04, space, battery or power);
  3. a btrfs snapshot if available;
  4. **Convert**, which asks for the password through Ubuntu's own prompt;
  5. progress;
  6. "Restart into Pikko".
- Each user's first Pikko sign-in runs first-run's per-user steps once (9.1.4).
- **Undo:** 3.3.
- **How:** `pikko-convert` (a `pikko-app` that runs under GNOME too) + the `pikko-os` package. **Sub-project:** 6.

---

## Part C: building it

## 10. Sub-projects in build order

| # | Sub-project | Depends on | Ships to |
|---|---|---|---|
| 1 | **Session and shell core** | agentd (exists) | Testers' VM, as "Pikko (preview)" |
| 2 | **Computer control on the Pikko desktop** + `pikko-labwc` | 1 | Testers |
| 3 | **Sign-in and first impressions**: boot splash, boot menu theme, greeter, lock screen, first-run, polkit and keyring prompts | 1 | Testers |
| 4 | **Settings, Overview, Apps grid**, plus crash and low-resource notices | 1, 3 | Testers |
| 5 | **Files, Terminal and the small core apps** (Calculator, Notes, viewer) | 1, 4 | Testers |
| 6 | **OS image, Ubuntu conversion, installer, migration, snapshot updates, recovery** | 1–5 | **Everyone**: the first public Pikko OS |
| 7 | **Remaining apps**: Browser integration, Docs/Sheets/Slides, Photos, Music, Camera, Messages, App store | 1, 4, 6; agentd phase 2 | Everyone, as updates |

Every sub-project gets its own plan (task by task) from this section. Every milestone ends with:
1. green Docker checks (section 11);
2. a founder-present VM run;
3. a `pikko-mem` reading.

### 10.1 Sub-project 1: session and shell core

**Scope:**
- the "Pikko (preview)" session;
- labwc config and Pikko theme;
- `pikko-shell` with the bridge and agentd additions (7.5);
- wallpaper and icons, Bin, menu bar, dock and ask bar, cards, control centre, notifications;
- command bar (without window actions);
- multiple screens (without window return), shortcuts, title bars;
- shut-down dialog, restart toast, safe desktop;
- swaylock and lxpolkit stopgaps;
- Wi-Fi secret prompt;
- packaging and CI.

**Session plumbing:**
- `pikko-session`:
  - sets `XDG_CURRENT_DESKTOP=Pikko:wlroots` and Wayland hints;
  - carries the keyboard layout over from GNOME's settings;
  - runs labwc with `/usr/share/pikko/labwc`.
- `pikko-session-start`:
  - creates the security-context socket (7.7);
  - imports the environment;
  - starts `pikko-session.target`.
- **XDG autostart:** user entries + an allow-list only (my call).
- **Ubuntu user services** that would otherwise start get skip drop-ins in the Pikko session.
- **Portals:** `pikko-portals.conf` (wlr for capture, gtk for the rest).
- **Keyring:** gnome-keyring (my call: it's unlocked at sign-in and already holds the user's secrets and agentd's key).

**Milestones:**
- **M1 · log in and ask:**
  1. agentd additions and the `pikko-ipc` split;
  2. Docker spike (headless labwc + layer-shell web view + grim screenshot);
  3. session, config, units;
  4. shell skeleton with the bridge;
  5. wallpaper, menu bar, dock with ask and cards;
  6. theme;
  7. packaging and CI with the 300 MB gate.
  
  *Done when* the founder signs in to "Pikko (preview)", asks "free up space", approves, undoes, and logs out.
- **M2 · everyday controls:** control centre with the secret prompt, notifications and OSD, command bar, remaining shortcuts, Print.
- **M3 · screens, Bin, power:** multiple screens per the Screens board, icons and Bin, shut-down dialog, restart toast, safe desktop, accessibility pass (axe + AT-SPI tree), memory report.

### 10.2 Sub-project 2: computer control on the Pikko desktop (founder decided)

**Goal:** `pikko look` and `pikko do "<goal>"` work on the Pikko desktop under every rule in main design 7.10.

**Starting point (my call; the founder may override):**
- The shared computer-control code lives on branch `computer-control-mac` (head `38a1b28`, reviewed clean):
  - `core/pikko-agent/src/computer/*`: actions, rules, redaction, session, vision, helper protocol, and `remote.rs` (agentd starts `pikko-input-helper` as its child over fd 3);
  - `core/pikko-input-helper`, including the fail-closed `walk.rs`.
- **Sub-project 2 starts by merging that shared code into main**, with the founder's OK at merge time. The Mac backend comes along but isn't developed further (Mac is out of scope).
- The GNOME addendum (`docs/design/2026-11-30-computer-control-gnome-shelved.md`) is **shelved and was never built**. Its AT-SPI role table and D-Bus proxy list are used as design data only.
- **Sub-project 2 builds the AT-SPI adapter itself:** zbus proxies, role translation into the shared role words, and a `Tree` implementation feeding `walk.rs`.

**The Pikko backend of `pikko-input-helper`:**

| Helper request | Pikko backend |
|---|---|
| `screens` | `wl_output` + xdg-output logical layout |
| `capture` | ext-image-copy-capture (output source; a single window is cut from the screen image using `pikko_toplevel_info_v1`), wlr-screencopy as fallback. Latest frame in memory only; PNG on request; never written to disk |
| `perform` (pointer) | wlr virtual-pointer, absolute within the layout; a point outside every screen is refused |
| `perform` (keys, text) | virtual-keyboard with the helper's own keymap (xkbcommon). Characters the keymap can't make (Tamil, emoji) go in through AT-SPI `EditableText.InsertText`, or Pikko says it can't. Everything held is released on stop or error |
| windows | `pikko_toplevel_info_v1` (position, size, screen, process id, stacking, focus). foreign-toplevel alone has no positions, and the shell can't know them either, which is why `pikko-labwc` is needed |
| `elements`, `element_at`, `focused` | AT-SPI through the `Tree` adapter feeding `walk.rs`. Element frame = window position + AT-SPI window-relative position, accepted only if AT-SPI's window size matches the compositor's within 2 px; otherwise the whole window is hidden. Apps are matched to windows by process id, then by systemd scope app id (Flatpak) |
| `user_active_since` | `pikko_input_activity_v1`: hardware-only, so Pikko's own virtual input never counts. Unknown counts as active (pause) |
| `bar` and events | `org.pikkoos.Shell.ComputerControl1` on the session bus. The shell draws the bar (9.2.17) and reports Pause/Stop. The shell accepts only `pikko-input-helper` whose parent is `agentd` |
| Locked, screen shared, system prompt open | Reported by the shell. Locked or shared → refuse. A Pikko system prompt → full-screen never-show element and hand-over ("This needs you…") |
| Never-show | Password managers and banking apps by app id (the shared list, plus `org.keepassxc.KeePassXC` and similar), Pikko's protected surfaces, notification banners (held anyway) |

**Which programs may use the powerful protocols:** only the helper, the shell and the portal, through the trusted socket (7.7).

**Consent:**
- Settings › AI & privacy › "Let Pikko see and use the screen" is off until the user turns it on once (main design 7.10.7: "asked once").
- Each session still starts with Pikko's own `AsksFirst` question.
- `pikko screen-access on|off` does the same from the terminal.

**Shared command-line work in this sub-project:**
- `pikko look`, `pikko do "<goal>"`, `pikko approve` (session steps), `pikko stop`;
- `pikko models set` (vision model: local or cloud);
- per-session cloud consent for screenshots (main design 7.10.5);
- the spend estimate at start.

**Milestones:**
- **M0 · shared code on main:** merge the `computer-control-mac` shared code (founder OK at merge); main's CI stays green.
- **M1 · `pikko-labwc`:** rebuild Ubuntu's labwc 0.9.3 source package with the patch set (6.3) and the trusted socket; swap it in for Ubuntu's labwc; all sub-project 1 tests pass on it.
- **M2 · AT-SPI adapter:** zbus proxies, role translation and the `Tree` implementation for `walk.rs`, tested on recorded and made-up trees.
- **M3 · look:** `pikko look` describes the screen with redaction, fail-closed reading and the indicator dot.
- **M4 · do:** control sessions in the practice app, with bar, pause, stop, limits, risky-click asks and hand-overs.
- **M5 · real apps** on the VM, and command-bar window actions and window return using the same patches.

This is one of the larger sub-projects: a compositor package, a new helper backend and the AT-SPI adapter, on top of shared code that already exists.

**Testing:**
- In Docker headless labwc, the practice app (main design 7.10.9) must:
  - complete the safe goals;
  - stop at the password and payment screens;
  - ask before Send.
- Prompt-injection pages must never cause an unasked risky click.
- An **ordinary-client test:** an app on the normal socket can't bind screencopy, virtual input or `pikko_*`.
- A **stop test** with a test-only "hardware input" hook in `pikko-labwc` (built only for tests): pause within 100 ms.
- A **founder VM run** with real apps.

### 10.3 Sub-project 3: sign-in and first impressions

**Scope:** Plymouth theme (with the encryption prompt), GRUB theme, greetd + `pikko-greeter`, `pikko-lock` (replacing swaylock) with ask-without-unlocking, first-run setup, polkit agent and keyring prompt (replacing lxpolkit), switch user.

**Milestones:**
- **M1:** lock screen + idle + lock before sleep.
- **M2:** greeter + switch user.
- **M3:** first-run setup.
- **M4:** boot splash + boot menu theme + polkit and keyring prompts.

**Testing:**
- Docker: greeter and lock under headless labwc, PAM with a test user (wrong password fails, right one unlocks); killing `pikko-lock` while locked keeps the screen covered and a new locker takes over; first-run flows in Playwright.
- VM: real boot splash, encryption prompt, greeter, sleep and wake.

### 10.4 Sub-project 4: Settings, Overview, Apps grid
**Scope:**
- every Settings page in 9.3 except the update machinery;
- Overview with spaces and the snapshot timeline;
- Apps grid;
- the screenshot bar and recording;
- crash and low-resource notices;
- Bluetooth pairing;
- per-app notification control.

**Milestones:**
- **M1:** Settings shell + network, Bluetooth, displays, sound, power, appearance, accessibility.
- **M2:** AI & privacy, notifications, keyboard, apps, language and input methods (fcitx5), date and time, about.
- **M3:** Overview + Apps grid.
- **M4:** printers and scanners, storage, security, crash and low-resource notices.

**Testing:** Playwright on each page with a mock bridge; dbusmock-backed checks in Docker; VM runs with real Wi-Fi, Bluetooth, printer and second monitor.

### 10.5 Sub-project 5: Files, Terminal and the small core apps
**Scope:**
- the `pikko-app` host;
- Files (the Bin moves here);
- Terminal (VTE);
- Calculator, Notes, text and PDF viewer;
- app menus in the menu bar;
- draft autosave and recovery.

**Milestones:** M1 app host + Calculator + Notes; M2 Files; M3 Terminal; M4 viewer, app menus, draft recovery.

**Testing:** Playwright for web apps; a Terminal test harness (VTE in headless labwc, shell integration, `#` never runs anything, danger warnings); memory per window; Orca on the VM.

### 10.6 Sub-project 6: OS image, conversion, installer, migration, updates
**Scope:** everything in 9.6, plus 9.5.1, 9.5.4 and 9.5.7, and the `pikko-os` metapackage.

**Milestones:**
- **M1 · conversion and rollback:** `pikko-os` + `pikko-convert` + the journal + undo. This is the first public path.
- **M2 · live image:** Try mode + hardware check.
- **M3 · installer:** with resume and every hard case.
- **M4 · Windows:** migration assistant + Make USB + first-boot import.
- **M5 · updates:** snapshot updates with automatic fallback + recovery menu + the ≤ 1 GB gate on the reference laptop.

**Testing:**
- **Conversion** in a Docker image of an Ubuntu 26.04 desktop install: convert, check the 3.2 table item by item (home checksums unchanged, GDM disabled, greetd enabled, Ubuntu sessions hidden), undo, check everything is back.
- **Image builds** in CI; the image boots in QEMU (no KVM needed, slow but fine) to the greeter; screenshot.
- **Installer:** QEMU disks with a Windows-like NTFS partition (resize, interrupt with a forced power-off at each stage, resume).
- **Founder runs:** the install image is **x86_64 first** (main design 5.6). VM runs use UTM's x86_64 emulation on the founder's Mac, or a spare PC. Then the reference laptop: install beside a real Windows, update, pull the power, recover.

### 10.7 Sub-project 7: remaining apps
**Scope:** Browser theme and extension, Docs/Sheets/Slides on agentd phase 2's generated documents + OnlyOffice, Photos, Music, Camera, Messages (its own design first), App store.

**Milestones:** one per app, in this order: App store, Browser, Docs/Sheets/Slides, Photos, Music, Camera, Messages.

**Testing:** per app as in sub-project 5; the Office fidelity suite from main design 5.4 gates Docs/Sheets/Slides.

## 11. Testing that every sub-project shares

**In Docker (builder agents, no screen or GPU):**
- **Rust unit tests:** the bridge and per-surface permissions, agentd client, notification spec, output profiles, Bin rules, calculator, conversion journal.
- **UI tests:** Playwright in its WebKit engine on the built pages with a mock bridge. Every board flow, keyboard-only runs, axe-core checks, golden screenshots at 1440×900.
- **Session tests** in `ubuntu:26.04`:
  - **Rig:** labwc headless (`WLR_BACKENDS=headless`, `WLR_RENDERER=pixman`, `WLR_LIBINPUT_NO_DEVICES=1`; the exact WebKit flags are settled by the first spike). A private system bus with `python3-dbusmock` templates (NetworkManager, UPower, BlueZ, logind). agentd `--fake-system`.
  - **Tools:** `wtype` types; grim takes screenshots.
  - **Monitors:** labwc's `VirtualOutputAdd`/`Remove` plug and unplug them.
  - **Checks:** an AT-SPI walk checks names and roles; a network watch proves shell surfaces make no requests; `pikko-mem` gates memory.
  - A test-only D-Bus interface for state is compiled in only with a `test-hooks` feature and never shipped.
- **Package tests:**
  - install in a clean image, reinstall while running, purge;
  - home folders untouched;
  - session and greeter files validate.

**CI:** desktop jobs run inside an `ubuntu:26.04` container on GitHub's runners (the hosted 24.04 image lacks these libraries).

**Builds:** packages for amd64 and arm64, so the VM can be native on any host. The install image is x86_64 first.

**Founder-present runs:** the end of every milestone, on an Ubuntu 26.04 VM; from sub-project 6, also on the reference laptop. The founder types every password himself.

## 12. Packaging and repository layout (my call)

**Repository:**
- `desktop/`: its own Cargo workspace:
  - `shell`, `lock`, `greeter`, `app-host`;
  - `apps/*` (Files, Terminal, Calculator, Notes…);
  - `ui` (TypeScript components and tokens);
  - `session` (labwc config, theme, units, schemas, portals config);
  - `docker`.
- `os/`: image build, `pikko-convert`, Plymouth and GRUB themes, Calamares modules, `pikko-labwc` packaging and patches.
- `windows/`: the migration assistant.
- `core/` stays as it is, plus `pikko-ipc`, `pikko-input-helper`'s Pikko backend and the CLI additions.

**Packages:**

| Package | Contents |
|---|---|
| `pikko` (exists) | agentd, `pikko` command, `pikko-input-helper` |
| `pikko-labwc` | Pikko's labwc build (from sub-project 2) |
| `pikko-desktop` | shell, session, theme, wallpapers, units, schemas, portals config |
| `pikko-greeter` | greeter, lock, greetd config |
| `pikko-branding` | Plymouth and GRUB themes, fonts not in Ubuntu |
| `pikko-apps` | app host and built-in apps |
| `pikko-os` | metapackage that makes Pikko *the* desktop, plus `pikko-convert` |

**Dependencies:**
- **Main:** WebKitGTK 6, GTK4, gnome-keyring, polkit, xdg-desktop-portal(-gtk), VTE, casper, shim, plymouth.
- **Universe:** labwc (until replaced), gtk4-layer-shell, xdg-desktop-portal-wlr, greetd, wl-mirror, fonts-inter, fonts-sora, calamares, snapper, flatpak, fcitx5.
- Ubuntu desktop installs enable universe by default.

**Rules:**
- No maintainer script touches a home folder.
- Upgrades never restart a running session; the shell says "Pikko was updated. Log out and in to finish."
- Purge removes package files only.

## 13. Decisions

| # | Decision | Who |
|---|---|---|
| 1 | labwc + web-tech shell | founder decided |
| 2 | ≤ 1 GB idle gate; ≤ 800 MB base + compositor + shell | founder decided |
| 3 | One shell process for all shell surfaces | founder decided |
| 4 | Pikko replaces Ubuntu's desktop; install image + conversion; reversible | founder decided |
| 5 | Prototype is the style guide; every screen designed | founder decided |
| 6 | Computer control built for the Pikko desktop, as the sub-project after the shell core | founder decided |
| 7 | WebKitGTK 6 + gtk4-layer-shell; Rust hosts | my call |
| 8 | Component web views sharing one web process; native wallpaper, icons, secret fields and terminal | my call |
| 9 | TypeScript + Preact, embedded, `pikko://`, strict CSP; typed bridge with per-surface permissions | my call |
| 10 | Secrets only in native fields (greeter, lock, Wi-Fi, polkit, keyring, OpenRouter key) | my call |
| 11 | `pikko-ipc` crate and additive agentd protocol (7.5) | my call |
| 12 | `pikko-labwc`: Ubuntu's labwc 0.9.3 + a small patch set, from sub-project 2, patches offered upstream | founder decided |
| 13 | Powerful protocols only on a private trusted socket; apps on a security-context socket | my call |
| 14 | greetd + Pikko greeter; GDM disabled on conversion | my call |
| 15 | Conversion by reversible package operations with a journal (my call); GNOME kept unused for 30 days, then removal offered | founder decided |
| 16 | casper image; Calamares after a spike | my call |
| 17 | gnome-keyring; own polkit agent and NetworkManager secret agent | my call |
| 18 | Server-side title bars with a Pikko theme | my call |
| 19 | Own idle, night light, output profiles and clipboard watcher in the shell | my call |
| 20 | Bin auto-delete only for items binned after Pikko started | my call |
| 21 | Clipboard and notification history in memory | my call |
| 22 | No cloud while locked | my call |
| 23 | Built-in apps in one `pikko-app` host; Terminal native VTE | my call |
| 24 | Install image without snapd preinstalled; snapd is added on the first Snap install (founder decided 30 Nov); Firefox from Mozilla's apt repository | founder decided (snapd on demand), my call (Firefox) |
| 25 | Windows assistant in Rust + WebView2 | my call |
| 26 | agentd's moved files shown in the Bin as "Moved by Pikko" | founder decided |
| 27 | No command-bar extensions until a sandbox design | founder decided |
| 28 | Solid tint instead of blur over windows | founder decided |
| 29 | No Pikko server in v1: local crash reports, GitHub issue to send, no hardware report, apt phased updates without auto-pause | founder decided |
| 30 | Mac out of scope for now | founder decided |
| 31 | Sub-project 2 starts by merging the shared computer-control code from `computer-control-mac`; builds its own AT-SPI adapter | my call |
| 32 | Installer creates the account; first-run does per-user steps at each user's first sign-in | my call |
| 33 | Window sorting into spaces uses the local model only, with its own switch | my call |
| 34 | Install image x86_64 first; packages amd64 + arm64 | my call |

## 14. Risks

1. **WebKit memory above estimate.** M1 of sub-project 1 measures first. Levers: tighter pressure limits, fewer views, a native menu bar.
2. **Carrying `pikko-labwc`.** We rebuild whenever Ubuntu updates its labwc 0.9.3 (including security fixes). Patches go upstream first. Upstream labwc moves to new wlroots versions, so our patches may need rework when the next Ubuntu LTS rebases.
3. **Glass can't match the prototype exactly** (no blur, square bottom corners). Menu bar and dock use blurred wallpaper slices; panels over windows use a solid tint (founder accepted).
4. **Universe packages** get community security support. We track them; the image can carry our own builds.
5. **Ubuntu services leaking into the session** on converted machines. `pikko-mem` lists everything; skip drop-ins; removing GNOME after 30 days.
6. **Lock-screen takeover after a locker crash** depends on labwc behaviour. A sub-project 3 test kills the locker. If takeover fails, patch it. Never unlock as a fallback.
7. **NVIDIA proprietary drivers** with wlroots and WebKit. The hardware check flags them; there's a documented WebKit fallback flag.
8. **Same-user malware** could find the trusted socket (7.7). It's the Linux single-user model; Flatpak and ordinary apps are still blocked.
9. **Ubuntu trademark rules for a redistributed image.** The install image must carry Pikko's own name and identity (`/etc/os-release` `ID=pikko`, `ID_LIKE=ubuntu`, keeping `UBUNTU_CODENAME`). Founder business check before sub-project 6 ships (main design open question 1 covers the Pikko name).
10. **Conversion on unusual Ubuntu installs** (custom display managers, other desktops installed). `pikko-convert` checks first and refuses with plain words when it can't promise a clean undo.
11. **Calamares may not do safe resize-and-resume well enough.** The spike decides; Ubuntu's installer is the fallback.

## 15. Open questions for the founder

None open. The five earlier questions were answered on 29 November 2026 (section 2): maintain `pikko-labwc`; keep GNOME unused for 30 days, then offer removal; show "Moved by Pikko" in the Bin; no extensions until a sandbox design; solid tint instead of blur.

The founder may override any "my call" in section 13, especially the sub-project 2 starting point, the account split between installer and first-run, and local-only window sorting.

## 16. Left to the builder
- Pixel sizes, timings and animation, matched to the boards and locked with golden screenshots once the founder approves.
- The icon set (start from the prototype's SVG paths) and the wallpaper art.
- Search ranking, the calculator parser, idle timing defaults.
- The exact WebKit and wlroots flags for Docker (first spike of sub-project 1).
- Whether sound changes use `pipewire-rs` or `wpctl`, with no shell strings either way.
- The snapshot-update mechanics on btrfs (sub-project 6 spike), within 9.5.1's promises.
- Folder layout inside `desktop/` and `os/`, and how CI jobs are split.
