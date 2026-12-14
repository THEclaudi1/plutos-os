# Terminal: commands as blocks

Status: first step shipped on branch `terminal-blocks`. Product names stay as they are (Pikko Terminal); the rename to Plutos comes later.

The approved board (`AppTerminal`) shows each command as a block with a header (folder, git branch, run time, status), its output, a red edge when it failed, block actions, an assistant fix card under a failed block, an input area with context chips and a Command/Ask switch, tabs, and a saved-commands panel. This document says what the Terminal already had, how blocks are drawn on top of VTE, what the fix card does and sends, and what is left.

## What exists (before this change)

| Piece | Where | State |
| --- | --- | --- |
| Shell marks | `integration.bash`, `integration.zsh` (+ `bashrc`, `zdotdir`) | `prompt`, `command <len>`, `done <exit> <ms>`, `cwd`, `line` events over a per-pane 0600 FIFO with a 128-bit nonce; OSC 7 also printed |
| Mark parsing | `apps-core/src/term/events.rs` | `parse_line`, nonce checked, size limits |
| Prompt marks, gutter, jump, copy last output | `terminal/src/marks_ui.rs` | A row per prompt (`Record`), exit code and long durations drawn in a left gutter, Ctrl+Shift+Up/Down jump, Ctrl+Shift+Y copies the last output |
| `#` ask | `ask.rs`, `suggest_card.rs`, `apps-core/src/term/ask.rs` | `# question` sends only the question text to agentd (`SuggestCommand`, a model with no tools); the answer is shown, "Put at my prompt" types it and never presses Enter |
| Enter guard, danger bar | `pane.rs`, `danger_bar.rs`, `apps-core/src/term/danger.rs` | The typed line is read back and checked before Enter |
| Menus | `apps/data/menus/terminal.json` | File, Edit, View, Terminal |

So the data a block needs (where a command starts, where it ends, its exit code, its time, the folder) already arrived. What was missing: command text, git branch, a block model, anything drawn per block, block actions, a failure card, the chips and the mode switch.

### OSC 133 and why the FIFO stays the source

FinalTerm marks A (prompt start), B (prompt end, input start), C (output start) and D;exit are what the shell's three events already are:

| FinalTerm | Here |
| --- | --- |
| A, prompt start | `prompt` event; the row is read once the screen settles |
| B, input starts | the cursor column at that moment (`prompt_col`) |
| C, output starts | `command <len>` event; first output line |
| D;exit | `done <exit> <ms>` (with the run time, which D does not carry) |
| OSC 7, folder | still printed, and also `cwd` over the FIFO, which wins |

The integration deliberately does not emit OSC 133 in the output stream. VTE's own shell signals carry no nonce, so any program printing `ESC ] 133 ; D ; 0 BEL` could forge "that command succeeded" or move block edges. The FIFO has a secret nonce per pane and carries the same facts. Emitting 133 as well would change `PS1` (B needs markers inside the prompt string), and the integration's rule is that it never changes what the person types or runs. If a later VTE reads 133 natively we can add the sequences for other tools, but this code would still ignore them.

New in the wire: `git <branch|->`. The shell finds the branch by walking up to a `.git` and reading `HEAD` (a plain file, `ref: refs/heads/<name>`, or a short hash when detached; a `.git` file for worktrees is followed once). It never runs `git`, so a huge repository costs nothing and nothing can hang; a `HEAD` that is not a regular file is not read. The branch is sent unencoded and must match `[A-Za-z0-9._/+@-]{1,100}`; the Terminal checks it again and drops anything else.

## How blocks are drawn on VTE

VTE draws and owns the text. Two ways to get blocks:

1. **Overlay on the marks (chosen).** A block is the run of rows from one prompt line to the next. A transparent, non-targetable GTK drawing layer sits over the terminal (a `GtkOverlay`) and draws a line between blocks, a side edge (red for a failure), a tint for the selected block, and chips on the command's row. A narrow column to the left of the terminal keeps the old gutter text (exit code, long durations) and takes a click to select a block. Positions come from absolute line numbers (scrollback line = vertical adjustment value + row) times the character height, redrawn when the terminal scrolls or its contents change.
   - Good: the real VTE keeps everything it does (selection, search, links, Sixel, resize, reflow, alternate screen, accessibility of the text). Nothing is copied.
   - Cost: no room is made for a header, so chips share the command's own row and are left out when the command is long; blocks cannot be collapsed or reordered; marks are lines, so they must follow scrollback (the 10 000-line limit makes absolute lines drift once the scrollback is full, as the gutter already did).
2. **One terminal (or text view) per command.** A GTK widget per block, output copied into it.
   - Good: a true header row, collapsing, per-block scrolling, exact look of the board.
   - Cost: this is a different terminal. Full-screen programs (vim, htop), reflow on resize, search, selection across commands, links, colours and Sixel would all have to be rebuilt, and output would be held twice. Too large and too risky for a first step.

Chosen: 1. Header chips are drawn on the command's row; the folder and branch also stay in the input strip. A real header row is the main thing the board has that this does not.

Block model: `apps-core/src/term/blocks.rs` (pure, tested). `BlockBook` turns the events into blocks: prompt line and column, first output line, exit code, time, command text, folder and branch captured when the command starts. The command text is read off the screen, never sent by the shell: from the end of the prompt to the first hard line break (a command that wrapped is one line to VTE), so output that arrived early is not taken for the command. The line where output starts comes from the rows the typed text fills, not from the cursor (a command that prints at once has already moved it). The read waits for a settled screen (20 ms, at most 120 ms) because the shell's report and the pty are separate paths. The output of a block ends on the line above where the command was reported done, which holds the next prompt; text printed with no final newline shares that line and is left out. A prompt with no command (empty Enter, Ctrl+C) is not a block. A prompt redrawn on its own line is one block.

### Block actions and keys

Free keys were checked against `window.rs`, VTE and the menu: used already were Ctrl+Shift+E, O, T, W, F, Up, Down, Y, B, P, C, V, Ctrl+Page Up/Down, Alt+arrows, Ctrl +/-/0. Ctrl+Shift+U is avoided (Unicode input in GTK input methods).

| Action | Key | Where |
| --- | --- | --- |
| Previous / next block (also selects it) | Ctrl+Shift+Up / Down (existing) | menu Terminal |
| Copy output of the selected block (else the last) | Ctrl+Shift+Y (existing) | menu, action bar |
| Copy command | Ctrl+Shift+K | menu, action bar |
| Run again | Ctrl+Shift+R | menu, action bar |
| Select a block | click its row in the left column, or jump to it | |
| Let go | "Done" in the action bar | |
| Command / Ask | Ctrl+Shift+Q | menu, switch |

The action row sits under the terminal (it first floated over the selected block, and on the rig the bar covered the next block's row, so it has a row of its own), shows the selected command, has accessible names, and every control is a real button. "Run again" types the command at the prompt and then goes through the same Enter check as anything typed (danger bar included). It works only while the shell is waiting at a prompt, only for one plain line, and when the folder differs from where it first ran, it only puts the command at the prompt for the person to run.

"Select the whole block" on the board means a block becomes the thing the actions apply to; VTE offers no call to select an arbitrary row range, so the selection here is the block's own (tint, edge and action row), not VTE's text selection.

### Accessibility, contrast, motion

- The layer is decoration. The same facts are text elsewhere: the gutter writes the exit code, the chip says "Failed, exit N", and the action bar's accessible name is "Actions for the block: <command>, failed with exit code N". The chips on the command's row are drawn, not text widgets, so a screen reader gets them from the action row and the input strip, not from the layer.
- In a high-contrast theme (name contains "contrast") the separators are near solid, edges are wider, and chip fills stronger. Failure is never colour alone.
- Nothing animates; there is nothing for reduced motion to turn off. Keep it that way: any later transition must check `gtk-enable-animations`.

## The fix card

When a command fails (nonzero exit, and not 130, 131, 141 or 143, which are the person stopping it), a card appears under the terminal, **only while the assistant is running** (agentd's socket is present). Assistant off: no card, and the Ask switch is disabled.

It can say two kinds of thing:

1. **A hint worked out on this device.** The failed block's output is read from the screen and matched locally (`apps-core/src/term/fixhint.rs`): a port in use (node, python, go forms) gives "Port 3000 is already in use by another program" and `lsof -i :3000`; "command not found" names the program. Nothing is sent anywhere, and the card says so.
2. **An ask to the assistant**, through the same `ask.rs` path as `# questions` (`SuggestCommand`, no tools, a card that checks the answer). The card shows the exact question first: "The command `npm test` failed with exit code 1. What single command would fix it?" That is the whole of what is sent: the command line (cut at 300 characters, one plain line or nothing) and the exit code, **never any output**. Nothing is sent until the person clicks "Suggest a fix". The answer is shown in the existing suggestion card with its own "Put at my prompt".

The board's example ("held by the server you started this morning, process 48122") needs the output and a process listing. The existing rule says terminal output never leaves the machine, so the card does not read the output to the assistant. The local hint gets close for ports (it names the port and offers the command that finds the process); it cannot name the process.

Buttons: with a command, **Run it**, **Explain**, **Not now**. Run it types the command at the prompt (Ctrl+E, Ctrl+U, then the text, validated as one plain line) and never presses Enter. Explain shows the longer explanation. Not now hides the card and returns focus to the terminal. Escape does the same. A new command also removes the card.

## Input area

The board has a custom editor with ghost suggestions. The shell (readline or zle) owns the line here: completion, history, vi mode, multi-line editing, prompts of any shape. Drawing and editing the line ourselves would mean replacing the shell's line editor, which is out of scope and risky. What is built is the strip under the terminal:

- Folder and branch chips from the shell's own events, updated at each prompt.
- A Command / Ask switch. In Command mode nothing changes. In Ask mode Enter does not run the line: the typed line is cleared from the prompt (Ctrl+E, Ctrl+U) and sent as a `#` question through the same card and the same rule (only the question text is sent). A line over 500 characters stays typed, nothing runs, and a note says why.
- A hint line saying what Enter will do.

No ghost suggestion. A later step could show the shell's own autosuggestion (zsh-autosuggestions, fish) or a history match as ghost text only if the shell reports it; that needs a new FIFO event and agreed rules for what leaves the machine.

## Tests

- `apps-core` unit tests: event parsing (A/C/D marks, branch, forged and malformed lines), the block model (build, status, selection, navigation, capping, command text), the local hints and the question builder.
- `pikko-terminal` clippy with `test-hooks`, `-D warnings`, and its existing tests, on Linux (the rig image); the crate links GTK 4.22 and VTE and does not build on macOS.
- Shell: the `__pikko_git` function was run on macOS bash and zsh against a repository, a worktree, a detached HEAD and a non-repository.
- Rig: the `Integration` test hook now reports blocks (command, folder, branch), the selection, the input strip and the fix card, so rig scripts can assert on them.

## Deferred

- A real header row per block (needs one terminal per block, or reserving rows); collapsing and per-block scrolling.
- Ghost suggestion and a custom input editor.
- Tabs styled as the board shows; the saved-commands side panel and "Save command" (needs a store that syncs to the phone, and a rule for what is saved).
- Marks that follow a full scrollback (absolute lines drift after 10 000 lines).
- The fix card reading output through the assistant (needs a privacy decision; today output never leaves the machine).
- A fix hint for more failures (permissions, missing packages, git errors), and naming the process holding a port.
- Emitting OSC 133 for other tools (see above).
