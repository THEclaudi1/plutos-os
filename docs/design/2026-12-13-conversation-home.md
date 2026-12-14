# Conversation home

Status: design and first build · 13 December 2026

**Goal (founder):** the home screen is not a desktop. It is one ongoing conversation with the person's assistant, which speaks first, keeps working in the background, and asks before anything that matters. "Just another UI for Ubuntu" is the thing to leave behind.

**Look:** the approved designs `Home.dc.html` (computer and phone) and `HomeFlows.dc.html` (opened card, giving a standing job, first start, choosing an assistant). Brand tokens are `desktop/ui/src/lib/tokens.css` (the Heart look). Motion follows `2026-12-12-motion-and-smoothness.md`: 120/200/280 ms, the existing easings, only opacity, scale, translate and rotate, `usePresence` for exits.

**Builds on:** the shell's layer-shell surfaces (`desktop/shell`, `desktop/ui/src/surfaces`), the typed bridge (`desktop/bridge`), agentd and its approval flow (`core/pikko-agent`, `core/agentd`), the command bar (Ctrl Space). The phone view is not part of this work; section 6 says where it plugs in.

## 1. Screens and states

One surface, `home`, one per session, on the main display, below every window, above the wallpaper. Menu bar stays as it is, with one new item: **N jobs running**.

```
 menu bar:  Plutos                         ● 3 jobs running   Wi-Fi  84%  Sat 8:02
 +--------------------+---------------------------------------------------------+
 | Working for you    |   Good morning                                          |
 |  ● Internship…     |   Saturday 12 December. Your brief, made at 8:00.       |
 |  ● College portal  |   [assistant text]  [file card]  [needs your OK card]   |
 |  ◐ Downloads…      |   [progress card]            [your message]             |
 |  ○ Morning brief   |                                                         |
 |  + Ask me to keep… |   +---------------------------------------------+       |
 |  Open a file or    |   | Ask Plutos, give it a job, or drop a file   |       |
 |  app    Ctrl Space |   |              Your assistant: <name>      🎤 |       |
 +--------------------+---------------------------------------------------------+
```

- **Rail** (left, 300 px): "Working for you", one tile per standing job: name, state dot (running = haze with a slow breath, waiting for your OK = light rust, idle = grey, paused = hollow), one line of status, a progress bar while running. A job not started yet is dashed. Under it "+ Ask me to keep doing something" (puts the composer in job mode) and "Open a file or app, Ctrl Space" (opens the command bar).
- **Thread** (centre, 760 px column): newest at the bottom, scrolls up to older. A greeting heading with the brief's date on the first card of the day.
- **Composer:** one field, "Ask Plutos, give it a job, or drop a file", a **+** for a file, the connected assistant's name, a microphone button. The microphone is drawn disabled with the label "Voice isn't ready yet" until there is speech input to talk to (left, section 12).

States:

| State | What shows |
|-------|-----------|
| **Normal** | as above |
| **Empty** (new thread, no jobs, brief off) | Greeting, one assistant line ("Nothing is waiting. Ask me something, or tell me something to keep doing."), three example chips ("Find my newest document", "Tidy my Downloads", "Every Sunday, remind me of deadlines"), an empty rail with only the two buttons. Chips fill the composer; they never run by themselves. |
| **First run** | The brief runs once on first start, so the assistant speaks first: it greets, says what it can do and that it asks before it sends, pays or deletes, and says plainly what is not connected (calendar). The first-run steps (section 9) come before this. |
| **Offline** | A slim banner above the composer, "No internet. I can still work on this computer." Asks that need the cloud say so in the answer; local asks, file search and the Ctrl Space finder work. Jobs that need the cloud wait and show "Waiting for internet". |
| **No assistant connected** | The assistant is agentd with no cloud key and no on-device model. The composer is still usable for local things (file search, settings changes). The assistant name shows "On this computer", and a card "Connect an assistant" with a button into Settings. The rail's "+ Ask me to keep…" is disabled with the reason as its label. |
| **agentd down or too old** | The existing `AssistantOff` / `AssistantTooOld` cards (Start it), as a pinned card above the composer. The thread is still readable. |
| **Many jobs** | The rail shows the ones that need attention first (waiting), then running, then idle, then paused; it scrolls inside its own column (no page scroll). With more than 8 jobs the idle ones fold into "7 more idle" which opens a list. The menu bar says "12 jobs running" only for jobs actually running; idle ones are not counted. The agentd cap is 20 jobs (section 5). |
| **Screen locked** | Nothing of the thread is visible: the lock screen covers it, as for every surface. Jobs do not start while locked. |

## 2. What replaces what

Gone from the home screen: the dock, the apps grid, desktop icons, the bin icon and folder-first home. Apps open from cards (a file or document card, a job result) or from **Ctrl Space** (the command bar: apps, files, windows, settings).

**What happens to the code.** Nothing is deleted in this build.

- **Dock** (`surfaces/dock`, `surfaces/dock/index.tsx`, `DockState`, `dock_*` host code): still built and tested, **not started** at session start. A test hook starts it (`PIKKO_TEST_NO_DOCK=0`, existing), which keeps its session tests running. The dock's agentd machinery (`DockAgent`: one card at a time, approvals offered once, pushed approvals queued, replay after the page restarts) is **reused by the home page**: the home page registers as the page that receives agent cards, and `agent_ask`, `agent_approve`, `agent_decline`, `agent_undo` are allowed from it.
- **Apps grid** (`surfaces/appsgrid`): not reachable from home (no "All apps" button). Still opens from the command bar's "Apps" and the shell's `ShellTarget::AppsGrid`. Left as is.
- **Desktop icons** (`native/icons`): not attached while home is on.
- **Command bar** (`surfaces/cmdbar`): becomes Ctrl Space. Keybinding `C-space` added to labwc's `rc.xml` beside the existing `W-space`. *Open question:* fcitx5's default switch key is also Ctrl+Space; a person with an input method set up loses it. Proposal: bind it only while no input method is configured, or let the person pick. Not done in this build.
- **Bin** window (`Files` app's Bin, `ShellTarget::BinWindow`): still there from Ctrl Space ("Bin").
- **First-run tour chip** (it lived on the dock): the home conversation is the tour. When the home page is ready while the tour phase is on, the host ends the tour (the assistant's first message does what the chip did).

If the founder later wants the dock back as an option, it is one setting away; none is added now.

## 3. Card types

A thread item is one of these. Every card has an accessible name (its title and kind) and every button is a real `<button>`.

| Card | Carries | What opens / what its buttons do |
|------|---------|----------------------------------|
| **Message** (assistant) | plain text, sometimes a short list | nothing |
| **Message** (you) | the text you sent | nothing |
| **Brief** | date, "made at 8:00", 2 to 6 lines, each from local facts (section 8) | a line about a job focuses it in the rail; a line about an approval scrolls to its card |
| **File / document** | icon by kind, name, "Spreadsheet. Documents › Physics", size, modified | **Open** (the file's own app: Office for documents, sheets and slides, Viewer for PDF and pictures, via the desktop's default), **Show in Files**, **Terminal** (a terminal; it does not change folder yet). The page holds a token, never the path (section 4). |
| **Needs your OK** | what job (or "you asked"), agentd's exact summary and detail lines, where it runs (this computer / cloud), what was not run, agentd's own button label | **Approve** (the label agentd gave, e.g. "Delete them"), **See the list** (shows agentd's `details`), **Not now**. Wired to `Approve` / `Decline` through `DockAgent`: once per id, only ids the host offered. |
| **Working** (progress) | job name, steps with done / now / todo marks, a bar | none while running; **Stop** pauses the job. Ends by turning into the result message. |
| **New job** (draft) | name, When, Looks at, Does, Asks you first, Never | **Start job**, **Change it** (puts the job's words back in the composer), **Try it once now** (one run, no schedule). Also drawn dashed in the rail until started. |
| **Review** (agent mode, *not built yet*) | one list of every change an agent run made: edited, created, moved, ran (what, where, in which app), the run's job or ask, and whether each part was done through the app directly or through the visible pointer (said plainly: "I used the mouse because this app has no other way in") | **Accept all**, **Undo** on one line, **Undo all**. Undo goes through agentd's existing change ids (`Undo { change_id }`) and the Bin; accepting only closes the card. The card is `open` until answered, so it is kept at the end of a trimmed thread like an approval (section 4). |
| **Setup** (onboarding in the thread, *not built yet*) | one question the assistant asks while setting up: who it is for (student or work), email and calendar, phone pairing by QR, or a starter job | the answer buttons, **Skip**, and **Later** (the card stays findable: the assistant offers it again from the rail's "Finish setting up") |
| **Notice** | a short sentence (offline, assistant off, job failed with the reason) | one optional button (Start it, Connect an assistant, Try again) |

The design's email-draft card (Send / Change it) needs an email tool that does not exist yet; its place in the thread is the approval card, which already shows agentd's lists. Left (section 12).

## 4. How the thread is stored

- **Where:** `$XDG_DATA_HOME/pikko/home/thread.json` (usually `~/.local/share/pikko/home/thread.json`), directory mode 0700, file mode 0600, written by the shell host (never by the page), atomically (temp file, rename), at most once every 400 ms.
- **Shape:** `{ "v": 1, "items": [ { "id", "kind", "at", … } ] }`. The page owns the item shapes; the host checks only the envelope.
- **Limit:** newest 400 items and at most 512 KB. Over either, the oldest are dropped on write, except approval and job cards that are still open. A thread that does not parse is moved aside as `thread.json.bad` and a new one starts (the person is told once).
- **Files are not paths on the page.** The bridge rule is that no call names a path. A file card is stored on disk with its path; when the thread is loaded the host swaps each path for a token it keeps for this session, and swaps the token back on save. A token the host does not know opens nothing.
- **Privacy:** the thread is a local file. It is never sent anywhere except (a) the single message the person types, to their chosen assistant, which is how an ask already works (each ask sends only its own text; no history is attached in this build), and (b) later, over the end-to-end relay to the person's own paired phones (the phone-control work). It is not logged, not in crash reports, not in the telemetry that exists, and "Clear conversation" (Settings, and a menu on the heading) deletes the file. "This device only" applies to asks as it does today.
- **After a restart:** approvals that were waiting are shown as "Expired when Plutos restarted. Ask me again." because agentd keeps pending approvals in memory only. Jobs are agentd's, so they continue.

## 5. Standing jobs

### 5.1 Data model (agentd, `pikko-ipc` additions)

```
JobSpec     { name, what, schedule, looks_at: [Scope], does, asks_first: [String], never: [String] }
JobSchedule { kind: "daily",  at: "08:00" }
            | { kind: "weekly", day: "mon".."sun", at: "18:00" }
            | { kind: "manual" }                      // "Try it once now", and jobs with no time
Scope       = files | documents | apps | storage     // what tools a run may use (below)
JobView     { id, name, what, schedule, looks_at, does, asks_first, never,
              builtin: Option<"brief">, state: idle|running|waiting|paused,
              step: Option<u32>, of: Option<u32>, status: String,
              last_run_unix, next_run_unix, runs_today }
```

- **Name** at most 60 characters, **what** at most 600, each list at most 8 entries of at most 120 characters. Text is cleaned of control characters as asks are.
- **Scope** is what the run may *touch*: `files` (find, read, list), `documents` (create and rewrite documents), `apps` (open, install made apps), `storage` (the cleanup tools). Each scope is a fixed list of tool-name prefixes in agentd. A tool call outside the job's scope is refused and the refusal goes in the result. Calendar, email and screen are not scopes in this build because there is no tool behind them; a job asking for them is saved and says "Calendar isn't connected" when it runs, never pretending.
- **Never** and **asks first** are words the run is told, and the model is reminded of them in the prompt; they are **not** the enforcement. Enforcement is the executor: every action a job takes is submitted as untrusted-input (`tainted`), so anything that is not read-only becomes "asks first" whatever the person's tier says (section 6).
- **Stored** in `$XDG_DATA_HOME/pikko/jobs.json` (0600, atomic write): `{ "v": 1, "jobs": [ { id, spec, paused, created_unix, last_run_unix, last_result } ] }`. A file that does not parse is moved to `jobs.json.bad` and agentd starts with the built-in job only.

### 5.2 Where they run

Inside agentd. A scheduler task wakes every 30 s (and when a job is created or "run now" is asked), takes the jobs that are due, and runs each through the **same path an ask uses**: model chosen by the router (device or cloud as the person's switches allow), tool schemas filtered to the job's scope, calls submitted to the executor with `tainted = true`. Local time is read with `localtime_r`; schedules are wall-clock ("every day at 8:00") and follow the time zone.

**Due rule:** a job is due when its latest scheduled time that has passed is later than its last run, and that time is less than 18 hours ago (so a laptop that was off at 8:00 still gets the brief when it wakes, but does not replay a week of missed runs). Weekly jobs: same rule with a 3 day window. Manual jobs run only on request.

### 5.3 How a run reports

New events on the existing event stream (additive; the protocol number stays 3, the feature `standing_jobs` in `Status` says agentd has them):

```
Response::Jobs(Vec<JobView>)                        // reply to JobList, and pushed on any change
Response::JobEvent { id, run, kind, text, lines, step, of, approval }
   kind = started | progress | result | question | failed | brief
```

- **progress** carries `step` and `of` (1/3 read the job, 2/3 working with the model, 3/3 writing the result) and a line like "Working on this computer".
- **result** is the answer text; **brief** is the same with `lines` (the brief's bullets).
- **question**: the run reached an action that needs the person. agentd publishes the executor's own `NeedsApproval` (same id, same lists, same expiry) and a `JobEvent { kind: question, approval: <id> }` so the thread can say which job asked. The job shows "waiting" until `ApprovalSettled`.
- **failed** carries plain words (cloud limit reached, no internet, assistant not set up).

The Pikko shell forwards these to the home page. The page also reads `Jobs` when it connects, and each job's last result, so a result that arrived while the shell was restarting is not lost (the page drops any `run` it already has).

### 5.4 Limits

| Limit | Value | Why |
|-------|-------|-----|
| Jobs | 20 | a rail that reads, a cap on work |
| Running at once | 2; the rest wait their turn ("Waiting for a free slot") | keeps the computer and the cloud bill calm |
| Model calls per run | 1 ask, at most 5 tool calls (the existing per-reply cap) | no loops |
| Runs per job per day | 24, and at least 5 minutes between two runs of one job | an hourly job is fine, a runaway is not |
| One run's time | 10 minutes, then it is stopped and reported | no stuck jobs |
| Cost | the existing monthly cloud cap applies to job runs exactly as to asks; when it is reached the run fails with the cap's words and the job keeps its schedule | one budget, no surprise |
| While locked | no job starts; a due job waits for unlock | the lock screen's rule |
| Safe mode | jobs do not run | agentd's rule |

## 6. Approvals

The rule: **anything that sends, pays, deletes or submits waits for an explicit OK.** This is not new machinery. It is agentd's existing approval:

1. A job's tool call goes to `Executor::submit_with(call, tainted = true, …)`. The executor turns "just does it" into "asks first" for tainted calls, never silent for changes that can't be undone, and refuses what can't be put back. If asking is needed it returns `NeedsApproval { id, plan }` and holds the call in `pending` with an expiry.
2. agentd publishes `Response::NeedsApproval` on the event stream (the way computer control already does) plus a `JobEvent::question` naming the job.
3. The shell's `AgentSignal::approval_card` turns it into the `NeedsApproval` card; `DockAgent` queues it, offers the id once, and answers it with one `Approve` or `Decline` from the home page. The result arrives as `ApprovalSettled`, and the thread shows what happened and Undo when there is a change id.
4. Nothing is approved by the page on its own, by a timer, or by a phone without a deliberate tap. An expired approval says so.

**Phone control (PR #38, not merged here).** It adds Progress and Question events. The design assumes only this shape: a job run's progress is one `JobEvent` stream with `step/of/text`, and a question is one approval id with agentd's lists. When #38 lands, its Progress maps to `JobEvent::progress` and its Question to the `question` kind, and the phone shows the same cards from the same events. Nothing in this build imports or waits for #38.

## 7. Ctrl Space

The rail's "Open a file or app" button and the keybinding open the existing command bar (`shell_open { target: command_bar }`): it already finds apps, files, windows and settings, and opens them in the right app. No second finder is built.

## 8. Morning brief

- **What:** a built-in standing job (`builtin: "brief"`, name "Morning brief"), **on by default**, daily at 08:00. It appears in the rail like any job, and **turns off** from the rail tile's menu (Pause), which agentd remembers; "Delete" is not offered for it, "Turn off" is. A job-card "Change time" is left.
- **When it is made:** at 08:00 local time, or when agentd starts after 08:00 and today's brief was not made yet (the due rule above). The very first start also makes one, so the assistant speaks first.
- **From what:** only local facts agentd already has, listed in a fixed order, no model call, no cloud:
  1. Standing jobs running now, and what each is doing.
  2. Approvals waiting (the executor's pending count), with a line to scroll to each.
  3. Jobs that failed since the last brief, in plain words.
  4. The next deadline, **if a calendar is connected**. No calendar exists in this build, so the line is "Your calendar isn't connected, so I can't see deadlines yet." That is shown once; if the person dismisses it ("Don't mention again") it is not repeated.
  5. Nothing at all to say: "Nothing is waiting and no jobs are running. Have a good day." Otherwise the brief starts "Here is where things are." and lists the lines above (the first brief of all appends the calendar line).
- **Never invented:** no line exists unless a fact backs it. Tests check that an empty system produces exactly the "nothing" sentence.
- **Off:** paused, the brief does not run; the thread has no greeting card; the rail tile reads "Off". The home still greets in the heading ("Good morning" by the clock) because that is a clock, not data.

## 9. First start and choosing the assistant

The design has three steps (name, assistant, phone). What exists today is the shell's first-run (`surfaces/firstrun`, `host/first_run.rs`, `firstrun_store`): steps `where` (where the AI may run), `key` (the cloud key, typed in a native field), `model`, `privacy`, `bring_over`. The assistant itself is agentd: a cloud key held in the keyring (`SetCloudKey`), the on-device model, the "This device only" switch, the assistant's name (`PrefsView.assistant_name`).

**Mapping (target):**

| Design step | Existing code it reuses |
|-------------|------------------------|
| 1 Your name | new field; stored as a pref (`AiPref::PersonName`, additive) |
| 2 Your assistant: Claude, ChatGPT, Gemini, Grok, on this computer | the `where`, `key` and `model` steps. "On this computer" is the device-only switch. The vendors' names are **data, not source**: `no-attribution.sh` forbids the vendor name in `core/`, `desktop/`, `os/` and `.github/` (only quoted cloud model ids are exempt), and the existing code obeys that by never naming a provider (it shows "cloud" and "this computer", and the model id as a string). The picker will therefore read its names from a list agentd serves from a data file outside those folders. *Open question for the founder:* that file, or an exemption for display names in the check. Not decided here. |
| permissions per assistant (files, screen, email and calendar, mouse and keyboard: On / Off / Ask each time) | `Tier` (`just_does_it`, `asks_first`, `off`) per action and the computer-control consent, shown as On / Ask each time / Off |
| 3 Your phone | the phone-control work |

**Decision (founder, 2026-12-13): screens, then chat.** After install a few short screens cover only the must-haves, then the assistant sets up everything else by chatting in the home thread. Every step is skippable and can be resumed later from the thread.

1. Screens: Wi-Fi (skipped when already connected), your name, choose and sign in to the assistant (the "Choosing your assistant" screen in HomeFlows), and what it may use (per-permission On / Ask each time / Off).
2. In the thread, as **Setup** cards (section 3): who it is for (student or work), email and calendar, starter jobs shown as **New job** cards to Start (morning brief, deadline watch, downloads tidy-up), and phone pairing by QR. The steps are a list the assistant keeps; "Finish setting up" in the rail reopens what was skipped. The cards are ordinary thread items, so setup survives restarts like the rest of the thread.

The screens reuse the shell's first-run steps (table above); the in-thread setup rides on the same card model and on the job cards that exist now. Neither is in this build unless noted in section 12.

**In this build:** the home page works with whatever the first-run steps already set up. The "No assistant connected" state links to Settings. The three-step restyle, the provider picker and the per-permission page are **left** (section 12): they touch the setup flow and the account sign-in, which is bigger than this build and should not be half-built.

## 10. Accessibility and keyboard

- **Landmarks and names:** `nav` "Standing jobs" (the rail), `main` "Conversation with Plutos" with `role="log"` and `aria-live="polite"` (new assistant messages are announced once; progress updates are not re-announced on every tick, only on step change), the composer is a labelled `textbox`; every icon button has a name; state dots are never the only signal (the tile's text says "Running", "Waiting for your OK", "Idle", "Paused").
- **Every action by keyboard:** Tab order is rail, thread, composer. In the thread, Up/Down moves between cards; Enter activates a card's primary button; Esc leaves a card. In the rail, Up/Down moves between jobs, Enter opens its menu (Pause or Resume, Run now, Delete, Show in thread). `/` focuses the composer from anywhere in the page. `Ctrl+Space` opens the finder. `Ctrl+Enter` sends from a multi-line composer; Enter sends.
- **Approval cards** take focus when they arrive only if the person is not typing; otherwise they are announced, and focus stays. The buttons are plain buttons in reading order (approve, details, not now). No button is the default when the card is destructive: Enter on the card does nothing; the person presses a button.
- **Reduced motion and contrast:** cards fade only (the existing `[data-reduce-motion]` tokens), the working dot's breath stops, high contrast follows `hc.css`. Text scales with the text-size setting (rem tokens). Contrast is the tokens' own, checked by the axe test.
- **Reading order of a card** is title, state, body, buttons.

## 11. Test plan

- **Rust, agentd** (`core/pikko-agent/tests/standing.rs`): schedule maths (daily, weekly, DST-free fixed offset, due rule and catch-up window); create / list / pause / resume / delete; caps (20 jobs, 2 at once, 24 runs a day, 5 minute gap); persistence round trip and a corrupt file; run through a fake model: result event, question event with the executor's approval id, failure words, scope refusal; brief content from facts and the exact empty sentence; pause turns the brief off.
- **Compat** (`core/pikko-ipc/tests/compat.rs`): the new requests and responses round trip; every old request and response still serialises byte-identical; an old client's lines still parse; new fields are skipped when empty; the protocol number stays 3 and the feature `standing_jobs` is listed in `Status`.
- **Rust, shell-core** (`desktop/shell-core/src/home.rs`): thread envelope checks, size and item caps, path to token and back, unknown token, corrupt file.
- **Bridge** (`desktop/bridge/tests/decode.rs`): the new `home` surface and its namespace are allowed only where listed; every new call decodes; generated TypeScript is current.
- **Playwright WebKit** (`desktop/ui/tests/home.spec.ts`) with goldens: the home surface (empty, brief with cards, many jobs, offline, no assistant), and each card type (message, brief, file, approval, progress, new job, notice); behaviour tests (send, approve sends one `agent_approve`, decline, Start job sends one `home_job_create`, file Open sends one `home_open_file`, thread save debounce); keyboard-only run; axe; reduced motion; exits use `usePresence`.
- **Rig / session** (`desktop/docker/session-tests/t_home.sh`): starts the session with test hooks, checks the `home` surface is visible on the main output and the `dock` surface is not; calls `home_thread_save` / `home_thread_load` through the shell; creates, lists and deletes a job against the real agentd; an approval raised by a job run is shown on the home page and answered once.
- **Drafting a job:** the New job card is drafted from the person's words by a local rule (`draftFrom` in `desktop/ui/src/surfaces/home/model.ts`: "every Sunday evening ...", "keep my Downloads tidy"), not by the model. The person reads the card and changes it before anything starts. Having the model draft the card is left.
- **Opened-card layout (result of the check):** built with layer-shell. The home switches in place between the Bottom layer, all anchors, no reserved zone, and the Top layer, anchored top/bottom/left, 380 px reserved. Whether labwc places a new window in the room left is checked on the rig (`t_home.sh` takes screenshots of both shapes); the panel goes back to full width when the last app window closes.
- **Old tests:** which existing ones change and why is listed in the PR (the dock's own tests are not changed, because the dock is still built and started by their test hook).
- **Run on the remote runner** (`tools/remote-test.sh`), logs read, not the workflow's green tick.

## 11b. Agent mode (design only, not built)

Founder decision: agent mode is "like Cursor": background work plus a review. The assistant works through apps directly (Office documents and sheets, Files, Terminal, Calendar, email drafts) rather than by clicking, then posts a **Review** card (section 3) listing every change. The visible pointer (existing computer control) is only a fallback for apps it cannot reach, and the review says so.

How the thread and cards are built to take it:

- A thread item is `{id, kind, at, ...}`; a new kind needs no change to storage. Review is `kind: "review"` with `items: [{what: edited|created|moved|ran, label, app, change_id, via: direct|pointer, undone}]` and `open`.
- Every change already has a `change_id` in agentd (undo, the Bin, the timeline), so Undo one and Undo all are the existing `Undo`. A run's changes are grouped by a run id, the same one jobs events carry.
- A run is a standing-job run or an ask; job events (`Started`, `Progress`, `Result`, `Question`, `Failed`) cover the running states. A new `Review` job event kind would carry the grouped changes (additive, same feature rule).
- Approvals stay as they are: a step that needs an OK is a **Needs your OK** card first, so the review lists only what was allowed.
- Phone notifications map to events the home already has: Needs your OK (approval), Review ready (review), Done (result), Stuck (failed), Question (question). The lock screen text is only "Plutos needs you", never card content. This belongs to the phone-control work.
- A separate design pass covers the rest (tools, scopes, hard refusals).

## 12. What is in this first build, and what is left

**In this build**

- The `home` surface (Preact, layer-shell, below windows), started at session start in place of the dock; the dock and apps grid code are kept, built and tested but not started.
- The thread with real asks through agentd (the dock's ask path), persisted, size-limited, private.
- Cards: message, file (Open, Show in Files, Terminal), approval (real `Approve` / `Decline`), progress, new job, notice, brief.
- The opened-card layout: when a card opens an app, home becomes a 380 px side panel that reserves room (layer-shell exclusive zone), so the app opens beside the conversation. Back to full width when the last app window closes. This depends on labwc honouring the reserved zone for new windows; the session test checks it. If a window does not respect it, the app simply opens normally and the panel stays at the side.
- Standing jobs in agentd: create, list, pause, resume, delete, run now; daily and weekly schedules; scoped runs through the assistant; progress, results and questions on the event stream; stored on disk; caps; the built-in morning brief (on by default, can be turned off).
- Menu bar "N jobs running".
- Ctrl Space opens the existing command bar.

**Left (next builds)**

0. Onboarding "screens, then chat" (section 9) and the in-thread Setup cards; agent mode and the Review card (section 11b).

1. First start in three steps and the assistant picker with per-permission On / Off / Ask each time (section 9), including the person's name for the greeting.
2. The phone view and Progress / Question from phone control (#38).
3. Email and calendar tools: the email-draft card (Send / Change it), real deadlines in the brief, "Looks at" for calendar and email.
4. Voice input for the microphone button.
5. Thread context: each ask sends only its own text now; sending recent turns (with the person's say) is a separate privacy decision.
6. "Change it" on a job card as an edit form; changing a job's time; jobs that wait for a trigger (a file appears, a time before a deadline) rather than a clock.
7. Ctrl+Space and input methods (section 2), the terminal opening in a folder, drag-and-drop of files onto the composer (the **+** button and finder work).
8. A people-facing "Clear conversation" in Settings.
