"""Spike B probe job (P2, P4, P4b). A Python job module that:
  - reports progress with libcalamares.job.setprogress,
  - runs ONE fixed-argv program and reports failure by returning (title, message),
  - dumps the global-storage KEY NAMES and the non-secret values to $PIKKO_PROBE_EVENTS,
  - reads the password the `users` view stored, pipes it to a child's stdin (no file, no argv,
    no env), compares the child's answer with the fixture, never writes the password anywhere,
  - records whether rootMountPoint is set, and always works in the fixed TARGET (R11).
Env: PIKKO_PROBE_MODE=ok|fail, PIKKO_PROBE_EVENTS=path, PIKKO_PROBE_PW_SHA=sha256 of the fixture."""
import hashlib
import json
import os
import subprocess

import libcalamares

TARGET = "/target"  # fixed; rootMountPoint is never read for a decision
SHA256SUM = ["/usr/bin/sha256sum"]  # the one fixed-argv program


def pretty_name():
    return "Pikko probe job"


def pretty_status_message():
    return "Pikko probe job running"


def run():
    gs = libcalamares.globalstorage
    ev = {"target_used": TARGET}
    mode = os.environ.get("PIKKO_PROBE_MODE", "ok")
    path = os.environ.get("PIKKO_PROBE_EVENTS", "/tmp/probe-events.json")

    libcalamares.job.setprogress(0.1)
    libcalamares.utils.debug("PROBE progress 0.1")
    keys = sorted(gs.keys())
    ev["gs_keys"] = keys
    plain = {}
    for k in keys:
        if "assword" in k:
            plain[k] = "<secret, not recorded>"
            continue
        v = gs.value(k)
        if isinstance(v, (str, int, float, bool)) or v is None:
            plain[k] = v
        elif isinstance(v, list) and all(isinstance(i, str) for i in v):
            plain[k] = v
        else:
            plain[k] = "<{}>".format(type(v).__name__)
    ev["gs_values"] = plain
    ev["rootMountPoint_set"] = gs.contains("rootMountPoint")
    ev["rootMountPoint"] = gs.value("rootMountPoint") if gs.contains("rootMountPoint") else None

    libcalamares.job.setprogress(0.4)
    libcalamares.utils.debug("PROBE progress 0.4")
    if gs.contains("password"):
        pw = libcalamares.utils.obscure(gs.value("password"))
        out = subprocess.run(SHA256SUM, input=pw.encode(), capture_output=True, check=False)
        digest = out.stdout.split()[0].decode() if out.stdout else ""
        ev["password_piped_to_stdin"] = True
        ev["password_matches_fixture"] = digest == os.environ.get("PIKKO_PROBE_PW_SHA", "-")
        ev["password_len_nonzero"] = len(pw) > 0
        del pw
    else:
        ev["password_piped_to_stdin"] = False

    libcalamares.job.setprogress(0.8)
    libcalamares.utils.debug("PROBE progress 0.8")
    ev["view_saw_fullname"] = gs.value("pikkoViewSaw")
    qf = "/tmp/pikko-qml-choice.json"
    sf = "/tmp/pikko-qml-settings.ini"
    ev["qml_settings_file"] = open(sf).read() if os.path.exists(sf) else None
    ev["qml_xhr_file"] = open(qf).read() if os.path.exists(qf) else None
    ev["mode"] = mode
    failure = None
    if mode == "fail":
        rc = subprocess.run(["/usr/bin/false"], check=False).returncode
        ev["fixed_argv_exit"] = rc
        failure = ("Pikko probe failed", "Fixed program /usr/bin/false exited {}".format(rc))
    libcalamares.job.setprogress(1.0)
    with open(path, "w") as f:
        json.dump(ev, f, indent=1, sort_keys=True, default=str)
    return failure
