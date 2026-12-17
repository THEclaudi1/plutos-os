# Remote tests

Runs a shell command on a GitHub Actions runner instead of your own machine.

## When to use it

Any test that needs Docker, the rig, or QEMU, especially when your disk is nearly full.

## How

1. Push your branch (the script refuses if you have unpushed commits, and never pushes for you).
2. Run: `tools/remote-test.sh [--ref REF] [--label TEXT] -- COMMAND...`

   Example: `tools/remote-test.sh --label rig-smoke -- desktop/docker/rig-run.sh ./test.sh`

The script prints the run URL, waits, prints the last 200 lines of the command's log, and exits with the run's status. Logs and any `**/test-artifacts/**` or `os/target/out/**` files are kept as an artifact for 7 days (`gh run download <id>`).

## On our own computers

`--runner pikko-box` (or `--runner hetzner`) runs the command on the project's Hetzner computer instead of GitHub's machines. Set a computer up from the Mac with `tools/box-setup.sh --runner`, and take it off with `--remove-runner`.

The project's computers have two kinds of runner:

- `pikko-box` (the Hetzner computer, three slots, shared with another project's runners): remote tests started by hand, and ci.yml's light jobs (changes, no-attribution, core-appsrc, full-report) for this repository's own pull requests and branches, never a fork's. Each test container may use 9 GB.
- `integration` (the home PC, three slots, with KVM): only ci.yml's full runs, on every push to a `release/**` or `integration-*` branch. Remote tests never run there: remote-test.yml accepts only `ubuntu-24.04`, `ubuntu-24.04-arm`, `pikko-box` and `hetzner`.

Build output stays there between runs.

## Limits

- About 14 GB or more of free disk after cleanup.
- 5-hour cap per run.
- KVM may or may not be available; the log says "KVM: usable" or "NOT usable".
- Only people with write access can start runs.

## Public results

This repo is public, so run logs and artifacts are public. Never put secrets in a command or in test output.
