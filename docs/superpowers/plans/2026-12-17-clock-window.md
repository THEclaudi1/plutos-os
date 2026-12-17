# Clock, the window: implementation plan (part 2 of 3)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `pikko-app clock`: one quiet white page with the time, the next alarm, timers, alarms, a line to type in, a stopwatch and a world clock.

**Architecture:** `pikko-ringer` stays the only owner of alarms and timers and is the one place that understands typed sentences; the window asks it over the session bus and follows its `Changed` signal. The window's own file holds only the stopwatch and the cities. What can be decided without a disk, a clock or a window is in `pikko-apps-core` and tested with a pretend time. Clock draws its own window top, the first app to do so.

**Tech stack:** Rust 2024 (chrono, serde, zbus, glib for the system's time zones), GTK4 + WebKitGTK, Preact + TypeScript, labwc. Python for the city list, run once.

**Spec:** [2026-12-17-clock-design.md](../specs/2026-12-17-clock-design.md), approved. Part 1 and its plan: [2026-12-17-clock-ringer.md](2026-12-17-clock-ringer.md).

## Global constraints

Those of part 1's plan hold here too: no network from any app; no new Rust crate; fixed program arguments only; a page gets typed calls with integers and short text, never a path, a command or an address; unknown fields are refused; text from outside is only ever a text node; under 100 MB PSS for the window; plain words; type, colour and motion from the tokens, each exception with its reason; every build and test on the Ubuntu PC or GitHub, never on the Mac. And for this part:

- A sentence is understood or refused, never guessed. What isn't understood stays in the line.
- Clock uses the light tokens of the clean look from the start. One blue button at a time.
- The words about an alarm come from the ringer or from `clock::words`, not from the page.
- Names: at most 60 characters. A sentence: at most 200. Cities: at most 30. Laps: at most 99.
- The GeoNames list is downloaded by the one who runs the script, never by a test, a build or an installed computer.

## Review focus

What the design implies and is most likely to bite someone:

1. A sentence with a word Clock doesn't know, such as "every other Monday at 7" or "don't wake me at 8". It must refuse, not set the part it knows. (Task 1)
2. The ringer restarts or is updated while the window is open. The window follows the new one, and says so when there is none. (Task 6)
3. Two windows, or the desktop's card and the window, change the same alarm. The second sees the change, and an editor that is open on a deleted alarm says so and keeps what was typed. (Tasks 6 and 7)
4. A computer in another time zone than yesterday, with the window left open over midnight: the time, "Tomorrow" and the cities are right without reopening. (Tasks 6 and 7)
5. The window is filled, tiled to a side, tiny, or used without a mouse: the window buttons, moving and resizing still work, and nothing is cut off. (Task 5)

---

### Task 1: What a typed sentence means

**Files:** Create `desktop/apps-core/src/clock/phrases.rs`. Modify `desktop/apps-core/src/clock/{mod,words}.rs`.

**Interfaces, produces:**

```rust
pub enum Asked { Alarm(AlarmEdit), Timer { seconds: u32, name: String } }
pub enum NotClear { Unknown, NoonOrMidnight }          // .words() -> &'static str
pub fn understand<Z: TimeZone>(said: &str, h12: bool, now: DateTime<Utc>, zone: &Z) -> Result<Asked, NotClear>
pub fn words::days(days: Days, date: Option<NaiveDate>, today: NaiveDate) -> String
```

How it reads a sentence, so that nothing is guessed:

- It cuts off "please" and a beginning it knows ("wake me up", "set an alarm", "set a timer", "remind me to").
- What is left must be one block of time words (a time with days or a date, or a length) with a name before it or after it, not both. "timer" and "alarm" may stand between them.
- A name is refused when it holds a word that changes the meaning ("not", "every", "until", "cancel"), asks a question, or has another time or length in it.
- `Unknown`: `I didn't get that. Try “Wake me at 8 tomorrow” or “10 minutes for rice”.` `NoonOrMidnight`: `Is that noon or midnight? Say one of the two.`

Rules that the design leaves open: "wake me" names the alarm "Wake up" when no name is given, and "wake me in 20 minutes" is an alarm at the next full minute after that, since a timer is silent when the sound is off. One day by its name ("on Friday") rings once, with "every" or an s it repeats, and two or more days repeat. A name begins with a capital letter and loses a leading "the", "a" or "my" after "for".

- [ ] **Step 1: Failing tests,** as tables with Thursday 17 December 2026, 21:48 in Kolkata, each in 24 and 12 hour time:
  - all sentences in the design; "10 minutes", "10 min", "1h30", "an hour and a half", "90 seconds", "half an hour", "10 minute rice timer", "rice timer 10 minutes", "in 20 minutes call mum", "remind me to call mum in 20 minutes"; "7", "7am", "7:30 pm", "7.30" after "at", "half past 7", "quarter to 8", "seven thirty", "noon", "midnight", "tonight at 9", "8 in the morning"; "every day at 6", "weekdays at 7", "monday to friday at 7", "mon, wed and fri 6:30 gym", "weekends at 9", "on friday at 10", "24 december at 8";
  - 12-hour time: "at 8" at 21:48 is 8 AM tomorrow, at 7:00 it is 8 AM, at 9:00 it is 8 PM; "wake me at 8" is always 8 AM; "wake me at 12" is `NoonOrMidnight`;
  - refused: "", "8 or 9", "at 8 and at 9", "wake me at 25", "7:75", "13 pm", "alarm", "every day", "yoga", "every other monday at 7", "don't wake me at 8", "cancel my 7:00 alarm", "is there an alarm at 7?", "next friday at 7", "10 minutes at 7", "yesterday at 7", "midnight tomorrow", a sentence of 201 characters;
  - `words::days`: "Every day", "Weekdays", "Weekends", "Saturday and Sunday" only in a list of other days ("Weekends" for exactly the two), "Monday and Thursday", "Today", "Tomorrow", "Friday" within a week, "24 December" later, "24 December 2027" in another year.
- [ ] **Step 2:** `cargo test -p pikko-apps-core clock::phrases` fails. **Step 3:** Write it. **Step 4:** It passes.
- [ ] **Step 5:** Commit "Clock understands a typed sentence, or says that it doesn't".

### Task 2: The ringer answers sentences, undoes and lets you hear it

**Files:** Modify `desktop/apps-core/src/clock/keeper.rs`, `desktop/ringer/src/{service,sound,client,main}.rs`, `desktop/ringer/tests/sound.rs`, `desktop/docker/app-tests/t_ringer.sh`.

**Interfaces, produces:** `Keeper::put_back(id) -> Result<(), Refusal>`; on the bus `Say(s) -> u32` (its id), `PutBack(u32)`, `Hear()`; `AlarmState` gains `time` and `when`, `TimerState` gains nothing; `client::{state, say, set_alarm, switch_alarm, delete_alarm, put_back, start_timer, pause_timer, resume_timer, stop_timer, hear}`; `Want::Sample`.

- [ ] **Step 1: Failing tests.** Keeper: a deleted alarm and a stopped timer come back as they were, with their id; only the last one; one whose time came meanwhile rings; not after a 101st alarm took its place. Sound: a sample plays the chime once at full loudness, turns a muted output up and puts it back, and never interrupts what rings. `t_ringer.sh`: `Say "10 minutes for rice"`, a refused sentence's words arrive as the error, `DeleteAlarm` then `PutBack`.
- [ ] **Step 2:** Fail. **Step 3:** Write it. `Keeper` holds the last removed one in memory only. **Step 4:** Pass.
- [ ] **Step 5:** Commit "The ringer takes sentences and gives back what was deleted".

### Task 3: Cities

**Files:** Create `desktop/apps-core/tools/build_cities.py`, `desktop/apps-core/data/cities.tsv`, `desktop/apps-core/src/clock/cities.rs`. Modify `desktop/apps/photos-core/data/NOTICE`, the notices.

**Interfaces, produces:**

```rust
pub struct City { pub id: u32, pub name: &'static str, pub country: &'static str, pub zone: &'static str }
pub fn find(typed: &str) -> Vec<City>          // at most 6, best first
pub fn city(id: u32) -> Option<City>
pub fn words::apart(here_s: i32, there_s: i32, days: i64) -> String   // "Tomorrow, 5 hours 30 minutes ahead of you"
```

One line per city, biggest first: GeoNames number, name, country, zone, then its folded search words. The script folds accents; `find` folds the typed text with a small table for Latin letters. A match at the beginning of a name comes before one at the beginning of a later word, then the bigger city. The test fixture is a list of 30 cities.

- [ ] **Step 1: Failing tests:** "bom" finds Mumbai, "bangalore" Bengaluru, "sao paulo" and "São Paulo" the same, "london" the one in the United Kingdom first and Canada's after it, "new york", "xyz" nothing, "" nothing; every line of the real list parses, has a zone that chrono-tz knows, and no number comes twice; the list is under 1 MB; `words::apart` for behind, ahead, the same time, half hours, yesterday and tomorrow.
- [ ] **Step 2:** Fail. **Step 3:** The script and the code; the list is made on a runner, checked, and committed with its sha256 in NOTICE. **Step 4:** Pass.
- [ ] **Step 5:** Commit "A list of cities for the world clock".

### Task 4: The stopwatch, and what Clock keeps itself

**Files:** Create `desktop/apps-core/src/clock/stopwatch.rs`, `desktop/app-host/src/apps/clock/{mod,kept}.rs`.

**Interfaces, produces:** `Stopwatch { since: Option<Moment>, before_ms: u64, laps: Vec<u64> }` with `start, stop, lap, reset, elapsed_ms(&Now)`; `Kept { version, stopwatch, cities: Vec<KeptCity> }` in `$XDG_STATE_HOME/pikko/apps/clock.json`, written whole and renamed.

- [ ] **Step 1: Failing tests:** it counts over a closed window and a restart, stops, goes on, laps add up to the whole, 99 laps at most; a clock set back never makes it negative; a broken file starts afresh without an error on screen.
- [ ] **Step 2:** Fail. **Step 3:** Write it. **Step 4:** Pass. **Step 5:** Commit "A stopwatch that goes on without its window".

### Task 5: A window with its own top

**Files:** Modify `desktop/app-host/src/{window,backend}.rs`, `desktop/session/data/labwc/rc.xml`, `desktop/app-bridge/src/call.rs`. Create `desktop/docker/app-tests/t_window_top.sh`.

**Interfaces, produces:** `AppBackend::own_top(&self) -> bool` (false); `AppCall::AppMinimize`, `AppCall::AppMaximize` (and back), in `AppNs::Window`, for apps with a top of their own; event `window {maximized, active}`.

GTK decorates the window itself (an empty title bar, so it has its own shadow, round corners and edges to resize by), labwc leaves it alone by a rule for `org.pikkoos.Clock`, and a native `gtk4::WindowHandle` lies over the free part of the page's top 64 px between the words and the buttons: it moves the window, fills the screen on a double click and has the window menu. The page draws the three buttons.

- [ ] **Step 1: Failing test** with the test page in the real desktop: dragging the top moves the window; a double click fills the screen and gives it back; dragging an edge resizes it; Super+Left tiles it and Super+Up fills; Super+H puts it away; the three buttons work with the mouse and the keyboard; the corners are round and nothing dark is left around the page; the menu bar shows its name; a click on the words reaches the page.
- [ ] **Step 2:** Fails. **Step 3:** Write it. **If it doesn't hold up** the shared dark bar stays, and the founder sees a picture before the merge. **Step 4:** Passes; `t_hidden` and `t_calculator` still do.
- [ ] **Step 5:** Commit "An app can draw the top of its window".

### Task 6: Clock's side of the bridge

**Files:** Modify `desktop/app-bridge/src/{call,decode,lib}.rs`, `desktop/app-bridge/tests/{decode,pap}.rs`, `desktop/app-host/src/{cli,backend,window}.rs`, `desktop/app-host/src/apps/mod.rs`, `desktop/app-host/Cargo.toml`. Create `desktop/app-bridge/src/clock.rs`, the rest of `desktop/app-host/src/apps/clock/`.

**Interfaces, produces:** `AppId::Clock` (`org.pikkoos.Clock`, word `clock`), `AppNs::Clock`, and the calls `clock_state`, `clock_say {text}`, `clock_set_alarm {id, hour, minute, days, name, on}`, `clock_switch_alarm {id, on}`, `clock_delete_alarm {id}`, `clock_put_back {id}`, `clock_start_timer {seconds, name}`, `clock_pause_timer`, `clock_resume_timer`, `clock_stop_timer {id}`, `clock_hear`, `clock_stopwatch {press}`, `clock_find_city {text}`, `clock_add_city {id}`, `clock_remove_city {id}`. Event `clock` with a whole `ClockView { now, alive, sentence, alarms, timers, stopwatch, cities }`.

- [ ] **Step 1: Failing tests.** Bridge: only Clock may make them; hour 24, day bits over 127, 61-character names, 201-character sentences and unknown fields are refused. Backend, with a pretend ringer: the view after each change; `alive: false` when there is none, and back again; the view comes anew at each minute, after midnight and after the time zone changed, and only while there is a page.
- [ ] **Step 2:** Fail. **Step 3:** Write it. **Step 4:** Pass. **Step 5:** Commit "Clock talks to the ringer".

### Task 7: The page

**Files:** Create `desktop/ui/src/apps/clock/{entry.ts,index.tsx,clock.css,Alarms.tsx,Timers.tsx,Editor.tsx,Say.tsx,Stopwatch.tsx,World.tsx}`, `desktop/ui/tests/clock.spec.ts`. Modify `desktop/ui/build.mjs`, `desktop/ui/src/lib/mock-appbridge.ts`, `desktop/ui/tests/{harness.ts,a11y.spec.ts,pap-apps.spec.ts}`.

- [ ] **Step 1: Failing tests:** each page against its drawing (four pictures); every control by keyboard alone, in reading order; an alarm opens in its place, Save, Delete and Esc close it and the keyboard returns to its row; while one is open the line at the bottom is gone; a sentence that isn't understood stays, with the words; a new alarm is marked and offers Undo; a timer counts down between two views without drifting; names with markup stay text; with the ringer gone the sentence, the coral dot and "Try again" are there and the alarms can't be changed; text at 200 % and a 360 px wide window cut nothing off; no axe finding; high contrast 7:1; with Reduce motion nothing moves; the verbs "Set alarm", "Start timer" and "Switch alarm" are published and no alarm's name leaves with them unless the page shows it.
- [ ] **Step 2:** Fail. **Step 3:** Write it. **Step 4:** Pass. **Step 5:** Commit "The Clock window".

### Task 8: Clock is an app like the others

**Files:** `desktop/apps/data/{org.pikkoos.Clock.desktop,menus/clock.json}`, `desktop/ui/src/lib/appicons/org.pikkoos.Clock.svg` and `icons.gen.ts`, `desktop/apps-core/src/appmenu.rs`, `desktop/shell-core/src/hidden.rs`, `desktop/app-host/Cargo.toml`, `desktop/docker/apps-package-test.sh`, `desktop/packaging/changelog-apps`, the tests that count the apps.

- [ ] **Step 1:** The tests that list the built-in apps name Clock, and fail. **Step 2:** Add it: in the app grid, not pinned in the dock; menu View (Clock, Stopwatch, World clock) and File (New alarm, New timer). **Step 3:** Pass. **Step 4:** Commit "Clock in the app grid, with a menu and an icon".

### Task 9: The real thing

**Files:** Create `desktop/docker/app-tests/t_clock.sh`.

- [ ] **Step 1:** In the real desktop: type "10 seconds for rice" and Enter; the timer is in the window and in the ringer; close the window, it rings on the card; open it again, the stopwatch went on; kill the ringer with the window open, the window says so and recovers; under 100 MB PSS with the world clock open.
- [ ] **Step 2:** On the PC at the final commit: everything from part 1's last task, plus `t_clock`, `t_window_top`, and every app test that shares the window code.
- [ ] **Step 3:** Compare the window with the four drawings. A fresh reviewer (`opus`) reads the branch. Merge `origin/main` in. Pull request "Part of #75". Merge once CI is green.
