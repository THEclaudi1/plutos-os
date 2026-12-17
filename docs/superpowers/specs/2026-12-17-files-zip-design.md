# Files: open and make zip files: design

Status: waiting for the founder's OK. 17 December 2026. Issue [#78](https://github.com/plutos-operating-system/plutos-os/issues/78).
Drawings: [a zip, selected](2026-12-17-files-zip/zip-selected.png), [opened](2026-12-17-files-zip/zip-open.png), [while it extracts](2026-12-17-files-zip/zip-working.png).

## Why

Downloads and email attachments often come as zip files, and Files can't open or make them.

**Decided by the founder, 17 December 2026:** zip files are built alongside Clock, with a short design first. What they must do comes from issue #78. The rest is my call, and the calls most worth a second look are listed at the end.

## What there is today

Checked in the code on `main` (f468d3e3).

- Files never replaces anything: a taken name gets a number. A copy is written as `name.pikko-part` and renamed once it is whole. Undo moves the copy to the Bin (`desktop/app-host/src/apps/files/ops.rs`). Zip files follow the same rules.
- No job in Files shows progress or can be cancelled. This is the first, and it is made so that big copies can use it later.
- Files has no right-click menu. Actions are in the menu bar, the toolbar and the keyboard. The preview panel has none yet.
- Files only shows places in your home folder and on your drives. Anything else shows Home with a notice.
- Undo is one list, newest first, and it ends when Files closes.
- The library for zip files that Office uses (`zip` 2.6) is fine for making them. For reading strangers' zips it isn't: it reads the whole list before any limit applies, drops a file whose name comes twice, and searches the entire file for a list when the last one is broken.

## Goals

1. Someone who gets a zip by email has its files in two steps: open it, press "Extract here".
2. Whatever the zip holds, nothing is written outside the new folder, nothing is replaced, and nothing is left half done.
3. The window stays usable during a long job, and Cancel works within a second.

**It has failed if** a zip can put a file where the person didn't choose, fill the disk, or lose something that was there.

## Not included

- Passwords, other formats (`.7z`, `.rar`, `.tar.gz`), changing a zip after it is made, and opening a file straight from inside one.
- Extracting or compressing by asking the assistant. An assistant action in an app has two seconds to answer, and its undo can't follow a job that takes longer. It can already open a file in Files, and for a zip that shows the sheet below.

## What people see

**Opening a zip.** Double-click, Enter, or opening it from Firefox shows a sheet in Files: the name, "120 files, 486 MB when extracted", and the list of what is inside, each with its folder and size. The buttons are **Extract here** (Enter), **Extract to…** and **Close** (Esc). Nothing has been written yet. A long list shows the first 500 files and "and 1,204 more".

- Only real zip files get the sheet. Word files and e-books are zips inside too, and they keep opening as they do today.
- A zip opened from somewhere Files can't show, such as a mail program's temporary folder, gets the same sheet. Its first button is then "Extract to Downloads".

**Without opening it.** With a zip selected, the preview panel shows the same numbers and the same two buttons. They are also in the File menu.

**Where the files land.** In one new folder named after the zip, beside it. If everything in the zip is already in one folder, that folder is used as it is, so there is never a folder inside a folder of the same name. A single file gets a folder too, and so does a folder whose name starts with a dot: those names can change how programs start, so they never land straight in someone's home. "Extract to…" asks for the folder with the system's own dialog, and takes any place Files can show.

**Making a zip.** With files or folders selected, "Compress" is in the File menu and the preview panel. One item gives `Report.zip`, several give `Archive.zip`, beside the first one. The new zip is selected with its name ready to change.

**While it runs.** At the bottom, where messages already show: "Extracting Goa trip.zip", a bar, the percentage and Cancel. A second job waits its turn and says so. If the window is closed, the job finishes and a notification says "Goa trip.zip is extracted."

**After.** "Extracted Goa trip.zip." with Undo, which moves the new folder to the Bin with whatever was put in it since. Undo after Compress moves the new zip to the Bin. The Undo in a message takes back its own job, even if something else was done after it. Closing Files ends Undo, as it does today.

## Zips that want to do harm

Each row has a test that uses a zip made for it.

| What is in the zip | What Plutos does |
|---|---|
| A path that climbs out with `..` | Nothing is extracted. "This zip tries to put files outside its own folder, so Plutos won't extract it." |
| A path from the root (`/etc/…`, `C:\…`) or with `\` between folders | It becomes an ordinary path inside the new folder |
| Links, devices and other special files | They are left out, and the message says so: "2 links were left out." |
| A small zip that grows huge | The sheet shows the real size. If it doesn't fit, it can't start. If it is over 1 GB and over 100 times the zip's own size, Plutos asks first, with "Don't extract" as the main button |
| Sizes made up so that their sum comes out small | The sum is checked as it is added, and a sum too large to count doesn't fit either |
| A file that turns out longer than the zip said | It stops, and what it wrote is removed |
| More than 100,000 files and folders together, counting the folders that only appear in paths, or a list over 64 MB | "This zip has too many files for Plutos to open." It is refused before the list is kept in memory |
| Folders more than 64 deep | Refused the same way: "The folders in this zip go too deep for Plutos to open." |
| The same name twice, also when only big and small letters differ on a stick | The second gets a number |
| A name the disk can't hold (too long, or with control characters) | It is shortened or cleaned |
| A program | It stays runnable, but loses any right to run as someone else |
| The notes a Mac adds (`__MACOSX`, `.DS_Store`) | They are left out. They mean nothing here, and would put a folder in a folder |
| A password | "This zip has a password. Plutos can't open those yet." |
| Damage, or a file that only says it is a zip | "This zip is damaged, so nothing was extracted." Plutos looks for the list only where it belongs, in the last 64 KB, so a 50 GB file with the wrong name costs nothing |

Only the list is read when a zip is selected or opened. Nothing inside is unpacked until the person presses a button. A zip that is only selected is looked at after a short pause, and moving on stops the look.

**Enough room.** The files have to fit on the disk they go to. On the computer's own disk, anything over 100 MB also has to leave 1 GB free, since a full disk stops the desktop. The room is checked again while writing, as other programs use it too.

## Rules for both directions

- Work is written to a `.pikko-part` folder or file beside the result and renamed when whole, never over something that is there. Cancel or a full disk removes it.
- A crash, a power cut or a pulled stick can leave one behind. Files keeps a short list of its running jobs on the computer, and removes what they left the next time it starts with that disk present. It removes only what is on that list.
- Dates are kept. Names are written as UTF-8.
- **Compress** leaves out links and says so, and includes hidden files. If one file can't be read, it stops, says which one, and leaves no zip: a zip with something silently missing is worse than none.
- Zips over 4 GB work in both directions. Windows packs very large files in a variant called Deflate64; reading it takes one more small library (MIT licence).
- A job uses under 50 MB of memory whatever the zip's size, because data is streamed.

## How it is built

| Part | What it does |
|---|---|
| `desktop/apps-core/src/zips.rs` | Look, extract and compress, with the limits above. It is given an open zip, a folder, a way to report progress, a way to stop, the free space, and a way to rename that never replaces (Files has one; Rust's own library has neither). So every rule is tested without a window |
| Its reader | Our own, about 300 lines, for the zip's list only, so the limits hold while it reads. Unpacking uses the same decompression library as today. Making zips uses `zip` 2.6 |
| `desktop/app-host/src/apps/files/zip.rs` | Runs one job at a time on a worker thread, keeps the app alive until it ends, sends progress to the page at most five times a second, keeps the list of running jobs, and adds the undo step |
| `desktop/app-bridge` | Calls to look, extract, extract to, compress, cancel, undo one job, and list running jobs, and one progress event. The page still only holds tokens, never paths |
| `desktop/ui/src/apps/files` | The sheet, the buttons and the progress line. A page that comes back after Files was hidden asks which jobs are running |
| `desktop/apps/data` | Files becomes the program that opens `.zip`, and only that |

## Approaches considered

What a double-click does:

| | What | Trade-off |
|---|---|---|
| **A, recommended** | Show the sheet, with Extract here one key away | One more press than C |
| B | Open the zip like a folder, as Windows does | People change a file in there and lose the change. Nearly every action in Files would have to be switched off inside a zip |
| C | Extract at once, as a Mac does | Fast, but a huge or hostile zip is unpacked before anyone has seen it, and looking inside needs another place |

How it is unpacked:

| | What | Trade-off |
|---|---|---|
| **A, recommended** | Our own small reader for the list, and the decompression library already in Plutos, on a worker thread in Files | The safety rules are our own code, so they need the tests above |
| B | All of it with the `zip` library | Less code. But its limits come too late, and a repeated name is lost without a word |
| C | The `unzip` and `zip` programs | Two more packages, and their rules and messages instead of ours |
| D | A separate locked-down program | The strongest wall, for code that is already memory-safe. Worth it later if more formats come |

## Two pull requests

1. **Open and extract:** the reader, the sheet, the progress line, Cancel and Undo.
2. **Compress.**

Each is merged on its own once CI is green.

## Testing

- **Every row of the table above,** plus a check with thousands of random names and lists: the folder beside the destination is the same before and after.
- **Cancel, a full disk and a pulled stick** in the middle of both directions. After a crash, the next start removes what the job left and nothing else, also when a person's own file has a name ending in `.pikko-part`.
- **There and back:** a folder is compressed, extracted and compared, with hidden files, empty folders, names in Tamil and emoji, and a file over 4 GB.
- **Zips made elsewhere:** by Windows, a Mac and `zip` on Linux.
- **Undo:** two jobs, then the first one's own Undo.
- **Page tests** with the keyboard alone and the accessibility checks, and `t_files_zip.sh` in the real app: open, extract, undo, compress, and close the window halfway.

## Calls worth a second look

1. A double-click shows what is inside first; it doesn't extract at once.
2. The files always arrive in a folder, even a single one.
3. A zip with a `..` path is refused as a whole, rather than extracted without that file.

## Left to the builder

Exact sizes and spacing, the names of calls, which files are stored without squeezing them again, and small wording within the lines above.
