# Spike D result: an interrupted NTFS shrink

Measured with `os/docker/os-run.sh os/spikes/d-ntfs-shrink/run.sh` (build role, ntfs-3g 2022.10.3 from
the rig image, Ubuntu 26.04, image files only). Three runs gave identical tables.

**Headline: `ntfsresize` is not safe to interrupt and not safe to simply run again.** From its
second data-move write until its very last write (the boot-sector size field), a power cut leaves a
volume that **no ntfs-3g tool can open** (`ntfsresize`, `ntfsfix`, `ntfscat`, `ntfs-3g.probe` all fail).
Whether Windows can repair such a volume was **not measured** (no Windows in this rig; see "Not measured").
So Review Focus 1's expectation ("Windows still boots or says plainly to start Windows once") does not hold
for a shrink that has to move `$MFTMirr`. Per the plan, **Install beside Windows is Replace-only until the
founder decides** (Task 2 Step 3). Tasks 24, 26 and 29 must not assume a resumable resize.

## How it was measured

- 2 GiB NTFS image (`mkntfs -F`), 34 known files (4 large random files of 400/100/100/100 MB, 30 small ones)
  with recorded sha256, placed above 1.2 GB by filling then truncating three 400 MB fillers (so a 1 GiB
  shrink must move all ~712 MB of data).
- The real `ntfsresize --size 1G` (S1) and `--size 1500M` (S2) is killed with `SIGKILL` **just before its Nth
  write to the image**. The write is counted by a small `LD_PRELOAD` counter (built inside `run.sh`), so kill
  points are exact and repeatable; no sleeps. Calibration: S1 makes 166,992 writes (data move from write
  1,314; the last write is the boot sector); S2 makes 159,401.
- Kill points: **A** before the first write (n=1); **F** after the check flag is set, nothing moved (n=3);
  **B** middle of the data move; **C** all metadata written, before the boot-sector size field (the last
  write); in S1 also **D**/**E** either side of the first write that breaks the volume (n=1315/n=1316).
- After each kill: `ntfsresize --info -f`, `ntfsfix -n`, a dry-run `ntfsresize --no-action --size` without
  `-f`, `ntfs-3g.probe --readwrite` (on a copy), and `ntfscat -f` of every known file against its sha256.
  Then a plain re-run (`ntfsresize --size`), and if it refuses, `ntfsresize -f --size`. A completed shrink is
  followed by truncating the image to volume size + one sector (what the later partition shrink does) before
  the files are read back.

## RESIZE_INTERRUPT_STATES

Shrink 2 GiB to 1G (S1: `$MFTMirr` lies at the 1 GiB mark, so it must move):

| kill point | `--info -f` | `ntfsfix -n` reports "marked" | dry-run resize without -f | files (`ntfscat -f`) | re-run |
|---|---|---|---|---|---|
| A before the first write (n=1) | ok | no | ok (volume is clean) | intact | plain re-run completes, files intact |
| F flag set, nothing moved (n=3) | ok | no | refuses: "scheduled for check" | intact | plain refuses; `-f` completes, files intact |
| D one write before the break (n=1315) | ok | no | refuses: "scheduled for check" | intact | plain refuses; `-f` completes, files intact |
| E the break (n=1316, `$MFTMirr` record moved) | **fails** | n/a (fails) | **cannot open** | **unreadable** | nothing can resume it |
| B mid data move (n=84,153) | **fails** | n/a (fails) | **cannot open** | **unreadable** | nothing can resume it |
| C before the size field (n=166,992) | **fails** | n/a (fails) | **cannot open** | **unreadable** | nothing can resume it |

"Fails" is `Bad $MFTMirr lcn 0x1dcd6, want 0x3ffff` / `Failed to load $MFTMirr`: `ntfsresize` relocates
`$MFTMirr` first and writes its new place into the `$MFTMirr` file record, but the boot sector, which also
holds that pointer, is rewritten only by the very last write. `ntfsfix` exits 1 ("Volume is corrupt. You
should run chkdsk"), `ntfs-3g.probe --readwrite` exits 18.

Shrink 2 GiB to 1500M (S2: `$MFTMirr` stays below the new end, so it is not moved):

| kill point | `--info -f` | dry-run resize without -f | files | re-run |
|---|---|---|---|---|
| A (n=1) | ok | ok | intact | plain completes, intact |
| F (n=3) | ok | refuses: scheduled for check | intact | `-f` completes, intact |
| B mid data move (n=80,357) | ok | refuses: scheduled for check | intact | `-f` completes, intact |
| C before the size field (n=159,401) | **fails** | refuses: scheduled for check | intact | `-f` fails: cannot resume |

So the danger is not only the mirror move: even when the mirror stays put, the final tail (bitmap and
boot-sector pointers written one by one at the end) has a window (C) that cannot be resumed.

`ntfsfix -n` **never** says the volume is marked for a Windows check (it prints "processed successfully" on a
marked volume). It is not a usable detector. `ntfsresize --no-action --size N` **without `-f`** is: it exits 1
with "Volume is scheduled for check" on a marked volume.

After every **completed** shrink the volume is left marked for a Windows check (by design; Windows then runs
chkdsk on its next start), and the backup boot sector is not rewritten at the new end (`ntfsfix -n` exits 1,
"alternate boot sector BAD", until Windows or a repair rewrites it). A second `ntfsresize --size` on an
already-shrunk volume exits 1 with "Volume is scheduled for check" (so, without `-f`, it is not idempotent by
refusal; R13's "already at the target size, mark done" must be decided by reading the size with
`ntfsresize --info -f`, not by rerunning).

## RESIZE_RETRY_SAFE=no

A plain `ntfsresize --size` may be re-run only after kill points A, and (with `-f`) F, D and S2's B. It
**cannot** be run again after S1's B, C and E (the volume is unopenable) or after S2's C. No completed retry
ever changed a file (every retry that finished left all 34 sha256 equal), so the "retry lost a file" trigger
did not fire; the problem is that for most of the write sequence there is nothing to retry. Because which
window the power cut lands in is not knowable, resumability cannot be promised.

## HIBERNATED_PROBE

`ntfs-3g.probe --readwrite` exit codes, 64 MB test volumes:

| volume | `--readwrite` | `--readonly` | `ntfsresize --no-action --size` (no -f) |
|---|---|---|---|
| clean | **0** | 0 | 0 |
| hibernated (`hiberfil.sys` starting `hibr`) | **14** ("Windows is hibernated, refused to mount") | 0 | 0 |
| marked for check | **0** | 0 | **1** ("scheduled for check") |
| not NTFS (for scale) | 12 | | |

`ntfs-3g.probe --readwrite` detects hibernation (14) but **not** the marked-for-check state (0). Use
`ntfsresize --no-action --size N` without `-f` for the mark; use `--readwrite` exit 14 for hibernation;
18 means the volume cannot be opened at all.

## MARKED_FOR_CHECK_RULE

- A volume that is marked for a Windows check and is **not** one our own interrupted resize left (our ESP
  journal has no started `ResizeFs`): refuse Install beside. Say, in plain words: "Windows wants to check its
  disk. Start Windows once, let it finish, shut it down fully (not Sleep), then try again."
- Marked **and our own `ResizeFs` was started** (journal): run `ntfsresize --info -f`. Exit 0: it is safe to
  continue with `ntfsresize -f --size N` (measured intact in A/F/D and S2's B, never a lost file). Non-zero:
  stop; tell the user plainly that the disk needs Windows to repair it and that nothing has been written to
  their files by Pikko since; do not offer Resume.
- Never run `ntfsresize -f` on a marked volume without our own journal entry: that would skip Windows' check.
- Hibernated (`ntfs-3g.probe --readwrite` exit 14): refuse and say to restart Windows fully (not shut down
  with Fast startup / not hibernate); never delete `hiberfil.sys`.
- Because the window of an unopenable volume covers almost all of the write sequence when `$MFTMirr` must
  move, the safe design is to **not** shrink NTFS in place unless the founder accepts that risk: decision
  for the founder, see the controller report.

## Not measured (honest limits)

- Whether real Windows repairs an unopenable volume (E/B/C) with chkdsk. Needs the founder's spare Windows PC
  (Tasks 32 and 38 get it). Until then assume it may not.
- Windows-formatted volumes: `$MFTMirr` placement differs from `mkntfs`'s; the S1/S2 contrast above shows
  the behaviour depends on it. Real Windows volumes should be probed on the spare PC.
- Power cut at the hardware level can also lose writes that the kernel reported done; here a kill leaves every
  earlier write on the image (best case).
- ntfs-3g version is the rig's 2022.10.3; the installer's live image will carry the same Ubuntu 26.04 build.
