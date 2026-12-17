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

`--runner hetzner` (the default of remote-test.yml; `--runner pikko-box` means the same) runs the command on the project's Hetzner computer instead of GitHub's machines. Set a computer up from the Mac with `tools/box-setup.sh --runner`, and take it off with `--remove-runner`. It has to be on and running Ubuntu; a run waits for it otherwise. Running `--runner` again adds the runners that are missing (`PIKKO_RUNNERS`, three by default) and leaves the others, and any run on them, alone.

The project's computers have two kinds of runner:

- `hetzner` (three slots, shared with another project's runners): remote tests started by hand, and ci.yml's light jobs (changes, no-attribution, core-appsrc, desktop-lint) for this repository's own pull requests and branches, never a fork's. Each test container may use 9 GB.
- `integration` (the home PC, three slots, with KVM): only ci.yml's full runs, on every push to a `release/**` or `integration-*` branch. Remote tests never run there: remote-test.yml accepts only `hetzner` (or `pikko-box`, sent to hetzner), `ubuntu-24.04` and `ubuntu-24.04-arm`. The home PC's runners lose the old `pikko-box` label once this setup is merged.

Every CI job there starts from an empty workspace, but the build caches (cargo targets and registry, npm, sccache, images keyed by their Dockerfile) are shared between runs on one computer. That is acceptable only because nothing that signs or publishes runs there: releases, the testing channel and the add-on signing build and sign on GitHub's runners. What keeps a fork's pull request off these computers is the repository's rule that every outside contributor's run needs approval; never approve one that changes `.github/`.

## Limits

- About 14 GB or more of free disk after cleanup.
- 5-hour cap per run.
- KVM may or may not be available; the log says "KVM: usable" or "NOT usable".
- Only people with write access can start runs.

## Public results

This repo is public, so run logs and artifacts are public. Never put secrets in a command or in test output.
