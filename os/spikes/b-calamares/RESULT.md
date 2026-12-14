# Spike B result: Calamares as the installer frame

Verdict: **P1, P2, P4, P4b and P5 pass, so the plan does not stop.** P3 passes with two limits Task 30 must design around (below). P6 is recorded as yes.

Green run: https://github.com/plutos-operating-system/plutos-os/actions/runs/46476156226 (branch `sp6-track`, head 259143d), command `os/spikes/b-calamares/run.sh` on a GitHub Actions amd64 runner. Container, QEMU-free, no real disk. calamares 3.3.14-0ubuntu25.26.04.1, Qt 6.10.2, Python modules via Boost Python.

Note: `desktop/docker/rig-run.sh os/spikes/b-calamares/run.sh` (the plan's literal command) runs inside the rig, which has no docker, so `run.sh` is run directly on the host; it builds a derived `pikko-rig-calamares` image (FROM pikko-rig, apt installs `calamares qml6-module-qtquick-controls qml6-module-qtcore qt6-wayland tzdata`).

| Probe | Result | Notes |
|---|---|---|
| P1 | PASS | Starts with custom `branding.desc` (component `pikko`); 89253 sidebar pixels equal `#FF8A66` in the screenshot. Unknown-style warnings for `sidebarBackground` etc. are harmless in this build. `-c DIR` needs `DIR/qml/` (copy `/usr/share/calamares/qml`) and all of `disable-cancel`, `disable-cancel-during-exec`, `hide-back-and-next-during-exec`, `quit-at-end` in `settings.conf`. |
| P2 | PASS | Python job in `exec` called `libcalamares.job.setprogress` (3 log lines), ran fixed argv `/usr/bin/sha256sum` and `/usr/bin/false`; returning `(title, message)` made Calamares log the failure. |
| P3 | PASS, with limits | Custom QML view = the packaged `notesqml` module as an instance (`notesqml@pikkoview`, `qmlSearch: branding`, QML file in the branding dir). It renders, and reads data with `Global.value/contains/keys`. **Limits:** QML cannot write global storage (`Global.insert` is not a function; members are only `changed,contains,count,keys,value`), and cannot gate Next (`ViewManager.nextEnabled` is read-only; properties on the QML root bound to a checkbox did not change Next: enabled before and after). Gating works with `packagechooser` in `mode: required` (Next disabled, then enabled after selecting the item). A QML view can pass non-secret data to a job through `import QtCore; Settings { location: "file:///..." }` (needs `qml6-module-qtcore`; the job read `[pikko] choice="slider=42"`). XHR PUT to a file produced an empty file, so do not use it. No libcalamares dev headers are packaged, so a C++ view is not available. |
| P4 | PASS | Sequence welcome, locale, keyboard, users (view), our view, then `exec: [ pikkojob ]` only. Keys the `users` view fills: `fullname`, `username` (login), `hostname`, `password` (plus `setRootPassword`, `sudoersGroup`, `userShell`). `hostname` appears only with `users.conf` `hostname.location: EtcFile` (with `None` the field is hidden and the key absent); it is derived from the template (`pikko-test`). The job read `password` with `libcalamares.utils.obscure`, piped it to a child's stdin, the child's sha256 matched the fixture, no file or argv; the fixture text was not found under the output dir. `rootMountPoint` is Calamares's default `/` when no mount module runs (the key is present, not unset), never used: the job uses fixed `/target`. |
| P4b | PASS | With `pikkoseed` (stands in for `partition`'s output: a `partitions` entry) then Calamares's `mount` in `exec`, `rootMountPoint` = a `/tmp/calamares-root-XXXXXXXX` directory (mkdtemp). Task 30 passes that as `--target`. The real `partition` module was not run (needs a real device). |
| P5 | PASS | `QT_QPA_PLATFORM=wayland QT_ACCESSIBILITY=1 QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1 calamares -d -c CFG` under the labwc headless rig; Next/Install pressed with AT-SPI `do_action` (`module-probe/atspi.py press`). **Text must be typed with `wtype` (`rig_type`) after `atspi.py focustext|focuspw N`**; AT-SPI `set_text_contents` does not emit `textEdited`, so login and hostname are not derived and Next stays disabled. `loadmodule`/`testmodule.py` are not in the package. |
| P6 | recorded: yes | Qt exposes names for buttons (role `button`: Back, Next, Install, Cancel), check boxes, labels and list items. Text entries have **empty names** (role `text` / `password text`), so address them by order or label proximity. |

## Consequences for Tasks 29-30

1. Views that must hand data to jobs (`pikko-choices`, etc.): use `packagechooser` (gs key `packagechooser_<id>`), or QML with the `QtCore` Settings file (non-secret only), or tell the founder this needs Pikko's own screens. Secrets never go through these channels; only the `users` view carries the password, via global storage.
2. Gating Next from a QML view is not possible; gate with `packagechooser required`, or move the gate into the job-side check.
3. Password handling per R11 works: read from global storage inside the Python shim and pipe to stdin.
4. `users.conf` needs `hostname.location: EtcFile` for a `hostname` key; otherwise derive it in `pikko-install`.
5. Test driving: AT-SPI for buttons and focus, `wtype` for text.

Files: `run.sh`, `probes.sh`, `module-probe/` (config, branding, `pikkojob`, `pikkoseed`, `atspi.py`).
