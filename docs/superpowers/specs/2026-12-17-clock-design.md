# Clock, and the part that makes things ring: design

Status: waiting for the founder's OK. 17 December 2026. Issue [#75](https://github.com/plutos-operating-system/plutos-os/issues/75).
Drawings: [alarms](2026-12-17-clock/alarms.png), [timers](2026-12-17-clock/timers.png), [stopwatch](2026-12-17-clock/stopwatch.png), [world clock](2026-12-17-clock/world-clock.png), [ringing](2026-12-17-clock/ringing.png), [ringing while locked](2026-12-17-clock/locked.png), [missed](2026-12-17-clock/missed.png).

## Why

Plutos has no way to set an alarm or a timer, and the lock screen already says "Alarms, timers and weather are coming." Calendar ([#74](https://github.com/plutos-operating-system/plutos-os/issues/74)) needs the same missing piece: something that rings when no window is open. This builds it once.

**Decided by the founder, 17 December 2026:** Clock comes first, then Calendar, and each app gets a short design before it is built. What Clock does comes from issue #75. The rest is my call, and the calls most worth a second look are listed at the end.

## What an alarm runs into today

Checked in the code on `main` (f468d3e3).

| Today | So |
|---|---|
| While the screen is locked, every notification goes to the history without a sound, and unlocking doesn't show it. Focus, presenting and slideshows hold them back too (`desktop/shell-core/src/notify.rs`) | Nothing in Clock can rely on notifications, not even "you missed an alarm" |
| The computer goes to sleep by itself after 30 idle minutes plugged in, 10 on battery (`desktop/shell/src/services/sleep_timer.rs`) | An alarm set at bedtime would never ring |
| The usual way to hold off sleep, a logind idle inhibitor, also keeps the screen on and unlocked (`desktop/shell/src/services/idle.rs`) | Clock needs a narrower way |
| An app's process ends when its window closes | The ringing has to live outside the app |
| The lock screen is a program of its own, and is never sent notification text | It gets a smaller message of its own: what kind, and when |

## Goals

1. An alarm or a timer rings on time with no window open, on a locked screen, and after a restart once you have signed in.
2. One press stops or snoozes it: on the desktop or the lock screen, with the mouse or only the keyboard.
3. Clock never promises a ring that can't happen. It says so where the alarm is set.
4. Nothing leaves the computer, and everything works offline.
5. It stays light: under 10 MB for the ringing part, under 100 MB for the window, like every app.

**It has failed if** an alarm is silent without a word, if something rings and can't be stopped, or if one bad file can take the desktop down.

## Not included

- Waking a computer that is asleep or switched off. The issue leaves it out, and Clock says so.
- Ringing when you aren't signed in, or while someone else is using the computer. Clock says this too, and tells you afterwards what you missed.
- Choosing your own sound, alarms on the phone, or a timer in the menu bar.
- Ringing from the speakers while headphones are plugged in. It plays where sound plays now.

## What people see

### The window

About the size of Calculator, with four pages.

- **Alarms.** One row each: the time, the name, the days and a switch. "New alarm" asks for the time, the days (none means once) and a name, and has "Hear it". After saving, a line says "Rings in 7 hours 12 minutes."
- **Timers.** Six ready lengths (1, 5, 10, 15, 30 and 60 minutes), each starting at one press, or your own up to 24 hours, with a name. Several run at once, each with Pause, "Add a minute" and Stop.
- **Stopwatch.** Start, Stop, Lap and Reset. It keeps counting while the window is closed.
- **World clock.** This computer's time first, then the cities you add: the time there, the day when it differs, and "4 hours 30 minutes ahead".

Times follow the 12 or 24 hour setting. Deleting an alarm, a timer or a city offers Undo. An app menu has the four pages, New alarm and New timer.

One line at the top of Alarms always says whether alarms can ring, and it follows what is true at that moment. Timers has the same line, with "timer" for "alarm".

| When | The line |
|---|---|
| Plugged in | "Alarms ring while you're signed in on this computer, even when it's locked. Leave it plugged in with the lid open." |
| On battery, with something due later than the next hour | "On battery this computer goes to sleep, and an alarm can't wake it. Plug it in." |
| On battery otherwise | "Alarms ring while this computer is on, even when it's locked. They can't wake it from sleep." |
| The ringing part doesn't answer | "Alarms aren't working right now." with "Try again" |

The words come from the ringing part, so Clock and the assistant always say the same.

### When something rings

- **On the desktop,** a card at the top of the main screen, over everything, full-screen windows too: "Alarm, 07:00", its name, "Snooze 10 minutes" and "Stop". A timer has no Snooze; it has "Add a minute".
  - Focus, quiet hours, presenting and slideshows don't hold it back: the person set it for that moment. While presenting or in a slideshow it leaves the name out.
  - It never takes the keyboard from what is being typed. Super+P puts the keyboard in it, with Stop chosen. That key goes to the card about a new screen today; while something rings, it goes to the alarm first. A screen reader says the alarm and that key.
  - The assistant can't press it. The card joins the list of protected ones (`desktop/shell-core/src/protected.rs`), which a new card isn't on by itself.
- **On the lock screen,** a card above the password field with the kind and the time, "Snooze" and "Stop", and never the name. Tab reaches both from the password field. It takes the place of "While you slept" while it shows, so the password field never moves.
- **The screen turns on** if it was off, and goes off again later as usual. Ringing never keeps the computer open longer: if it was about to lock, it locks first, and then the screen comes on.
- **Two at once:** one card with a row for each, and one sound.

### The sound

One soft chime, made by a script in the repository, so there is no licence to check. It starts quiet and grows for 30 seconds.

**An alarm is heard even when the sound is off.** If the sound is off or very low, Plutos turns it up to a middle level while the alarm rings and puts it back after, unless the person changed it meanwhile. **A timer follows the sound setting** and always shows its card. An alarm that stays silent because the sound was off yesterday makes people oversleep.

### Staying awake

- **Plugged in:** while any alarm or timer is on, Plutos doesn't put itself to sleep. A shorter rule, such as "only the last 12 hours before it", breaks the promise: a computer left alone on Friday evening would be asleep long before Monday's alarm.
- **On battery:** only while something is due within the hour. For anything later, the line above says to plug it in.

The screen still turns off and locks as usual, and closing the lid or choosing Sleep still sleeps. If the ringing part doesn't answer, the computer sleeps as it does today.

### Late and missed

| What | What happens |
|---|---|
| Up to 10 minutes late (the computer just woke, or someone just signed in) | It rings at once |
| Later than that | It doesn't ring. A quiet card says "Your 07:00 alarm didn't ring. The computer was asleep or off." |
| Nobody answers an alarm | It rings for 10 minutes, then the card says "You missed the 07:00 alarm." |
| Nobody answers a timer | It rings for 2 minutes, then the card says "Your 10 minute timer ended at 15:20." |
| A one-time alarm that rang or was missed | It is switched off and stays in the list |
| Snooze | 10 minutes, as often as you like. It survives a restart, and Clock shows "Snoozed until 07:10" |
| The time zone changes | An alarm follows the time on the wall. A timer counts real time |
| Summer time skips the alarm's time | It rings at the first minute after the gap |
| The alarm's time comes twice that night | It rings the first time only |
| The computer sleeps during a timer | The timer goes on, so it rings on waking if it ended in the last 10 minutes |

**The quiet card** is the ringing card without sound. It stays until "OK", on the lock screen and on the desktop, and shows the latest miss for each alarm, not one per day away. On the lock screen it has the kind and the time only.

### The assistant

"Set a timer for 10 minutes", "wake me at 7", "stop the alarm" and "what alarms do I have" are understood by fixed phrases, without a model, so they work offline.

- Setting one doesn't ask first. It says what it did, with the same warning as Clock: "Alarm set for 07:00 tomorrow. Leave this computer plugged in with the lid open."
- To take it back, say "cancel it" or use the switch. The assistant switches alarms off and never deletes one. The general Undo doesn't cover this: it knows a fixed list of changes and is off while locked.
- For anything the phrases don't catch, the AI model can set, cancel and stop. It never gets the list, so alarm names stay on the computer.
- **While locked** it can set, stop and snooze, but not list, since a list shows names. The lock screen's line becomes "Locked: you can ask for music, alarms and timers here. Weather is coming."

## How it is built

| Part | What it does |
|---|---|
| The rules: `desktop/apps-core/src/clock.rs` | What is due, late and next, with the time and the time zone passed in. No disk and no clock of its own, so tests use a pretend time |
| **`pikko-ringer`**, a new small program without GTK, beside `pikko-drafts` | Owns the alarms and timers, waits, plays the sound with `pw-play`, and answers on the session bus as `org.pikkoos.Ringer1`. Nobody else writes its file. It starts with the session and starts again if it stops. It has no network access |
| The shell | Shows the cards, turns the screen on, and asks the ringer whether it has to stay awake before it sleeps, beside the checks `sleep_timer.rs` already makes |
| `pikko-lock` | Shows its own cards, and passes on Stop, Snooze and OK |
| Clock: `pikko-app clock` | The window. It keeps only the stopwatch and the cities |
| agentd | `clock.*` tools that call the ringer, the way `music.play_mix` calls Music. They belong to the group that doesn't ask first, like volume |

- **The file** is `~/.local/share/pikko/clock/clock.json`: private to the person, written beside and renamed into place. One that can't be read is set aside, never deleted, and Clock says so. At most 100 alarms and 20 timers, names up to 60 characters.
- **What is ringing** is published as an id, a kind and a time. A name is only given to a caller that asks for it, and the lock screen never asks.
- **Time.** It looks at the clock at least once a minute and right after the computer wakes, so a changed clock, zone or summer time is noticed. A jump of more than a day (a computer that starts with the wrong date) makes nothing ring and nothing missed.
- **Sound that must be put back** is written down before it is changed, so a crash can't leave the computer loud.
- **If the shell is down,** the sound still plays and ends by itself.
- **Cities.** A list of Clock's own: the 6,374 cities that have 100,000 people or are a capital, each with its country, time zone and older names, so "Bombay" and "Bangalore" find the city. A script makes it from GeoNames (CC BY 4.0, which the notices already credit for Photos). It is under 1 MB. The zone rules come from the system, so they stay right when a country changes them.
- **Colours** come only from the shared tokens, and the layout follows the clean look approved today: no tiles, thin lines, one filled button. Clock is dark like the other apps now, and turns blue with them.
- **Names** start with `org.pikkoos.` like everything else, and join the table in the code-rename design.
- **Calendar** later adds reminders as a third kind. Whether a reminder keeps the computer awake is for its own design.

## Approaches considered

Where the ringing lives:

| | What | Trade-off |
|---|---|---|
| **A, recommended** | A small program of its own | A few MB always in use, and one more part to package. A bug or a bad calendar file can only stop alarms |
| B | Inside the desktop shell | No extra program. But the shell would later read calendar files from outside, and a crash there takes the desktop with it (three in a minute start the safe desktop) |
| C | System timers that start a helper | Nothing runs while waiting. But every alarm becomes a system file, and short timers and snooze fit badly |
| D | Inside the assistant | It has a schedule already. But it stops while the screen is locked, and people can turn the assistant off |

## Three pull requests

1. **The ringing part:** the rules, `pikko-ringer`, the sound, the cards, staying awake. Nothing new to see until Clock exists.
2. **Clock,** with the city list.
3. **The assistant,** and asking on the lock screen.

Each is merged on its own once CI is green. Two fixes found on the way go in before them: [#87](https://github.com/plutos-operating-system/plutos-os/pull/87) and [#89](https://github.com/plutos-operating-system/plutos-os/pull/89), which brings the sleep times in Settings to life on installed computers.

## Testing

- **The rules,** with a pretend time: every choice of days, both summer-time changes, a time zone change, a clock set forward and back, late, missed, snoozed, and after a restart.
- **The real `pikko-ringer`** in Docker with a pretend sound player: rings with no window, again after `kill -9`, stops and snoozes, turns the sound up and puts it back, sets a broken file aside.
- **The lock screen:** the cards show the kind and the time, the name is nowhere on the page, Tab reaches the buttons, the password field doesn't move, and the password still works while it rings. A lock that was due still comes when something rings.
- **Sleep:** none while an alarm is on and it is plugged in, sleep on battery until the last hour, and the screen still turns off and locks meanwhile.
- **The assistant** can't press the card, and a request to the model never carries an alarm's name.
- **Clock:** page tests with the keyboard alone and the accessibility checks, and `t_clock.sh` in the real app. Memory is measured against the goals.

## Calls worth a second look

1. An alarm is heard even when the sound is off.
2. A plugged-in computer stays awake as long as any alarm or timer is on. That uses some electricity, all day for someone with a daily alarm.
3. The lock screen never shows an alarm's name.

## Left to the builder

Exact sizes and spacing, how the loudness grows, the names of bus methods, the shape of the file, and small wording within the lines above.
