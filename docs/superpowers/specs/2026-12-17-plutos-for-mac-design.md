# Plutos for Mac: design

Status: waiting for the founder's approval. Nothing is built yet.
Drawings: [screens.png](2026-12-17-plutos-for-mac/screens.png), numbered 1 to 8 below.

## Why

Students who stay on their Mac can't see what Plutos is. Today the Mac has a background assistant and a terminal command. This app gives it a face: press a key, ask, see what will happen, say yes, undo. It should be useful by itself, and make people curious about Plutos OS.

**Decided by the founder:** a Raycast-like app for the Mac, and later Windows (14 December 2026); one app in our own code with the Plutos look (approach A, 17 December). The founder let me choose the first actions and the rest; those are marked "my call".

## Goals

1. From any app, the bar opens and takes typing within 150 ms of the hotkey.
2. Three jobs work well from start to finish:
   - **Files:** find a file, and tidy a folder with a list first and a full undo after.
   - **Screen:** explain or help with the window you are in, from one look.
   - **Write:** make a document and open it in the app the Mac already uses.
3. Nothing changes without a list and a yes. Everything that changed can be undone, after a restart too.
4. A student with no technical help goes from download to a first answer without the terminal.

## Not in the first version

- Clicking and typing in other apps. The code exists (`core/pikko-input-helper/src/mac`), but it needs the Accessibility permission and much more testing. It comes next, once this version is liked.
- Clipboard history, snippets, window layouts, starting apps, plug-ins. Raycast does these well.
- Windows. The app's shell is written so it can move there, but the assistant itself (agentd) has to be ported first.
- The Mac App Store, whose sandbox blocks tidying folders and reading other windows.

**It has failed if** it feels like a worse Raycast, if it nags about Plutos OS, or if it ever loses or sends something the student didn't agree to.

## Approaches considered

| | What | Trade-off |
|---|---|---|
| **A, picked** | A small Rust app (`tao` window, `wry` web view) showing our own Preact pages | Reuses the look, the components and the test tools, and moves to Windows. The Mac-only parts (floating panel, hotkey, menu bar) need native calls. |
| B | Native Swift | Most Mac-like; a second app for Windows, and nothing shared. |
| C | A Raycast extension | Fastest; only for people with Raycast, and not our own app. |

## What the student sees

1. **The bar (1).** The hotkey opens it on the screen in use, over full-screen apps too, without taking the app behind out of focus. Esc or a click outside closes it. Empty, it offers the three jobs.
2. **Typing (2).** Files matching by name show as you type, from this Mac only. The first row is always "Ask Plutos". Nothing is sent anywhere before Return.
3. **Asking first (3).** A change shows as a list, grouped, with "See them" for every file. The button says what it does ("Move 41 files").
4. **Working (4).** Real steps from the assistant, with Stop. Closing the bar doesn't stop the work; the menu bar icon shows it is busy, and a notification says when it's done or needs an answer.
5. **Done (5).** What changed, and Undo.
6. **The screen (6).** It names the window, says whether the picture goes to the cloud, and asks every time. The picture is taken before the bar covers the window, held in memory only, and thrown away if the answer is no. Password fields, password managers and private browser windows are blacked out, as on Plutos OS.
7. **The menu bar icon (7).** Status, Ask, History and Undo, "This Mac only", Settings, "Try Plutos OS…", Quit.
8. **First time (8).** One screen: which model does the thinking, and the hotkey. With neither Ollama nor a key, files still work, and the screen says what needs a model.

Every answer carries a label: "on this Mac" or "cloud". Words are plain, short and in sentence case. Everything works from the keyboard and with VoiceOver, and follows Reduce Motion and Increase Contrast.

**Plutos OS** appears in one place, the menu item, which opens the website. No pop-ups and no reminders (my call).

## How it is built

**One app, `Plutos.app`,** holding four programs: the app itself (new, `mac/app`), `agentd`, `pikko` and `pikko-input-helper`. All are signed with the founder's Developer ID and notarized together.

- **The app** owns the window, hotkey and menu bar icon, and passes messages between the pages and agentd. It makes no decisions about what is allowed.
- **agentd** stays the only place that plans, asks, acts, records and undoes, through the messages in `core/pikko-ipc`: `Ask`, `Approve`, `Decline`, `Undo`, `History`, `Look`, `Stop`, `Subscribe`, `Status`.
- **The pages** are a new surface in `desktop/ui/src/surfaces/macbar`, using the existing tokens and components. They only get the messages they need; they never see a key or a full file path they can send back. Files are named by tokens the app hands out, as in the Plutos command bar.
- **The helper** takes the picture. It is the only program with the Screen Recording permission.

### What has to change in the assistant

| Today on a Mac | Needed |
|---|---|
| The screen switch is read from `gsettings`, which Macs don't have, so looking is always off | A Mac switch in agentd's own settings, off until the student first says yes |
| The helper isn't in the Mac download | It ships inside the app, started only by agentd |
| File changes with undo (`files.move`, `files.rename`, `files.trash`) are registered only in agent mode | On for this app, limited to Desktop, Documents and Downloads (my call); `trash` keeps its own 30-day area |
| There is no "tidy this folder" | One new tool that plans the moves by file type and date, shows them all, then runs them as one change with one undo. No model needed (my call) |
| Documents are made as Plutos files | On a Mac they are also exported to Word (`docs.export`) and that file is opened. PDF export looks for fonts in `/usr/share/fonts`, so it needs the app's own fonts first; it is left out of version one |
| Keys in the Keychain, spending limit, a local model through Ollama | Kept as they are |

### Beside the Homebrew version

One assistant per Mac. If `brew services` already runs agentd, the app uses that one when its version is the same or newer, and otherwise offers to replace it. `pikko` in the terminal keeps working either way. Settings and history are shared.

### Starting, updating, removing

- It starts at login if the student leaves that switch on (asked in Settings, not at first run), through the Mac's own login items.
- Updates: the app checks our GitHub releases as agentd does today, downloads the new version, checks its signature, and installs it at the next quit. Homebrew installs are updated by Homebrew.
- Removing the app removes its login item. Files the student made stay. Settings has "Remove Plutos's data".

### Getting it

A `.dmg` on the GitHub release and the website, and `brew install --cask`. macOS 14 or newer, Apple chips and Intel (my call).

## Hotkey

Option+Space, shown and changeable at first run. If Raycast is installed, Option+Shift+Space is filled in instead, because Raycast uses Option+Space by default (my call).

## When something goes wrong

| What | What the student sees |
|---|---|
| No model | "This needs a model. Choose one", with the two choices |
| agentd isn't running | The app starts it. After three tries: "Plutos couldn't start", with "Try again" and "Save a report" |
| Screen Recording not allowed | Why it's needed, and a button to the right page in System Settings. Asked the first time only |
| A file changed between the list and the yes | That file is left alone and named in the result |
| Undo can't put a file back | Which file and why; everything else goes back |
| Offline with a cloud model | "You're offline", and the request stays typed |

## Testing

- The pages: Playwright with a pretend assistant, in light and dark, as the other surfaces.
- The tidy tool and file undo: Rust tests with awkward cases (same names, links, a full disk, files changed midway, Tamil and emoji names).
- The app: built on GitHub's Mac machines for both chips. A smoke test starts the real app with a pretend assistant, opens the bar and sends one request.
- Screen looking: only against our practice app; never a real screen in a test.
- By hand before release, on the founder's Mac: the hotkey over a full-screen app, two screens, VoiceOver, first run on a clean account, and replacing a Homebrew install.

## Order of work

1. The bar, hotkey, menu bar icon and finding files, with the assistant as it is.
2. Tidy with undo.
3. Writing a document.
4. Looking at the screen.
5. First run, signing, the `.dmg`, updates.

The founder can try it on this Mac after step 1. Nothing is published without the founder's yes.

## Needed from the founder

- Approval of this design and the drawings.
- The Developer ID certificate and notarization credentials, put into GitHub's secrets by the founder, before step 5.

## Left to the builder

Crate names, how the panel is made in native code, animation details, the exact grouping rules for tidying, and how the pages are split.
