"""pikko-job: the one Calamares job of the Plutos installer (plan Task 30, R1, R11).

A thin shim. It runs `pikko-install stage <id>` once per stage, in the engine's fixed order,
with FIXED argv (`stage <id>`, plus `--target DIR` for MountTarget in Advanced only, where DIR
is the rootMountPoint Calamares's own mount module made and must be a mount point listed in
/proc/self/mountinfo, spike B P4b). Advanced runs in a SEPARATE Calamares run (settings-advanced.conf:
its own partition and mount modules, ruling P32). Everything else goes on STDIN as one JSON document, never
argv, env or a file:
  {"mode": "beside"|"replace"|"advanced", "linux_mb": N, "disk_id": "...", "typed_name": "...",
   "answers": {locale, keyboard, timezone, hostname, login, full_name, picture, encrypt, drivers, testing},
   "secrets": {"account_password": "..."}}
The account password is read from the global storage the `users` VIEW filled and exists only in
this process's memory and the child's stdin. Exit codes of `pikko-install stage` (plan Task 30A):
0 done, 20 paused (charger: PlugIn), 21 paused (stick: PutStickBack), 22 needs secrets, each with
its own screen; 3 refused (nothing changed): the CLI's own words under the refusal's screen title
(`refused` when it has none); 1 failed and anything else: generic_failure with the CLI's words
(which say whether the drive was put back). The CLI's stdout is one JSON line without secrets.
There is deliberately no `users` job in `exec` (R11): the account is made by the Configure stage.
`libcalamares` exists only inside a Calamares run, so it is imported inside `run()`; everything
else here is plain Python and is tested on its own (tests/t_unit.py, and against the real
binary in tests/t_contract.py)."""
import json
import os
import subprocess

INSTALL = "/usr/bin/pikko-install"
CHOICE = "/run/pikko-installer/choice.ini"
DONE = "/run/pikko-installer/done"
MOUNTINFO = "/proc/self/mountinfo"
STAGES = ["Checks", "SavePtable", "CreatePartitions", "Format", "MountTarget",
          "CopySystem", "Configure", "Bootloader", "Finish"]
# Advanced uses Calamares's own partition and mount modules (R1): our disk stages are skipped.
ADVANCED_SKIPS = ("SavePtable", "CreatePartitions", "Format")
EXIT_PLUG_IN, EXIT_STICK, EXIT_SECRETS = 20, 21, 22
EXIT_REFUSED = 3
MODES = ("beside", "replace", "advanced")


def pretty_name():
    return "Installing Plutos OS"


def pretty_status_message():
    return "Installing Plutos OS"


def stages_for(mode):
    return [s for s in STAGES if not (mode == "advanced" and s in ADVANCED_SKIPS)]


def read_choice(path=None):
    """The settings file the choices view wrote (QtCore Settings ini, one [pikko] group)."""
    vals = {}
    try:
        with open(path or CHOICE, encoding="utf-8") as f:
            for line in f:
                line = line.strip()
                if "=" in line and not line.startswith(("[", ";", "#")):
                    k, v = line.split("=", 1)
                    vals[k.strip()] = v.strip().strip('"')
    except OSError:
        pass
    return vals


def mount_points(path=None):
    pts = set()
    with open(path or MOUNTINFO, encoding="utf-8") as f:
        for line in f:
            parts = line.split()
            if len(parts) > 4:
                pts.add(parts[4].replace("\\040", " "))
    return pts


def target_ok(target, mounts=None):
    """--target must be a mount point (P4b); anything else is refused before it is passed on."""
    if not target or not os.path.isabs(target):
        return False
    real = os.path.realpath(target)
    return real in (mounts if mounts is not None else mount_points())


def argv_for(stage, mode, target=None):
    assert stage in STAGES
    argv = [INSTALL, "stage", stage]
    if stage == "MountTarget" and mode == "advanced":
        argv += ["--target", target]
    return argv


def payload_for(choice, answers, password):
    doc = {"mode": choice.get("mode"), "linux_mb": int(choice.get("linux_mb") or 0),
           "disk_id": choice.get("disk_id", ""), "typed_name": choice.get("typed_name", ""),
           "answers": answers, "secrets": {}}
    if password:
        doc["secrets"]["account_password"] = password
    return json.dumps(doc)


def run_stage(argv, payload):
    """Starts one fixed-argv stage; the payload goes on stdin. Returns (exit code, the CLI's one
    JSON line or None). The line holds plain words and a refusal id, never a secret; stderr is
    thrown away and nothing of either is logged."""
    p = subprocess.run(argv, input=payload.encode(), stdout=subprocess.PIPE,
                       stderr=subprocess.DEVNULL, check=False)
    line = None
    for text in p.stdout.decode("utf-8", errors="replace").splitlines():
        if text.strip():
            try:
                line = json.loads(text)
            except ValueError:
                line = None
            break
    return p.returncode, (line if isinstance(line, dict) else None)


# Refusal variant -> screen id. The SAME table as prep.py's SCREEN_OF (a unit test pins them equal;
# a Calamares job cannot import the preflight module, so it is kept here as a copy).
SCREEN_OF = {
    "BitLocker": "bitlocker", "IntelRst": "intel_rst", "DiskErrors": "disk_errors",
    "WindowsHibernated": "windows_hibernated", "WindowsMarkedForCheck": "windows_marked_for_check",
    "NeedPower": "on_battery", "NotEnoughSpace": "not_enough_space", "BiosBoot": "bios_boot",
    "NoUefiWindows": "no_uefi_windows", "DiskNameMismatch": "disk_name_mismatch",
    "UnsupportedLayout": "unsupported_layout", "UnfinishedInstall": "unfinished_install",
}


def refusal_screen(line, words):
    """The screen id of the refusal in the CLI's line ("BitLocker" or {"NeedPower": {...}})."""
    r = (line or {}).get("refusal")
    name = r if isinstance(r, str) else (next(iter(r)) if isinstance(r, dict) and len(r) == 1 else None)
    sid = SCREEN_OF.get(name) if isinstance(name, str) else None
    if sid == "unfinished_install" and isinstance(r, dict) and (r.get(name) or {}).get("replace_started"):
        sid = "unfinished_replace"
    return sid if sid in words else "refused"


def failure_for(code, words, line=None):
    """Title and body of the screen for a stage that did not exit 0. A refusal (3) changed
    nothing: the planner's own words, under its own screen's title. A failure (1 and anything
    else) shows what pikko-install itself says happened (rolled back or not); the generic body
    makes no claim of its own."""
    said = (line or {}).get("words") if isinstance((line or {}).get("words"), str) else None
    if code == EXIT_REFUSED:
        sid = refusal_screen(line, words)
        return words[sid]["title"], said or words["refused"]["body"]
    key = {EXIT_PLUG_IN: "on_battery", EXIT_STICK: "stick_removed",
           EXIT_SECRETS: "needs_secrets"}.get(code, "generic_failure")
    s = words[key]
    if key == "generic_failure":
        return s["title"], said or s["body"]
    return s["title"], s["body"].replace("The battery is at {percent}%.", "The battery is low.")


def answers_from(gs):
    def val(k, default=""):
        return gs.value(k) if gs.contains(k) else default
    conf = val("localeConf", {})
    lang = conf.get("LANG") if isinstance(conf, dict) else None
    zone = "/".join(x for x in (val("locationRegion"), val("locationZone")) if x)
    return {"locale": lang or val("LANG", "en_US.UTF-8"), "keyboard": val("keyboardLayout", "us"),
            "timezone": zone or "UTC", "hostname": val("hostname"), "login": val("username"),
            "full_name": val("fullname"), "picture": None, "encrypt": False}


def load_words(base=None):
    """screens.toml: next to the assembled configuration (../../copy from this module's directory;
    Calamares gives no __file__, so `base` is job.working_path) or in the installed package."""
    import tomllib
    dirs = ["/usr/share/pikko-live/calamares/copy"]
    if base:
        dirs.insert(0, os.path.join(base, "..", "..", "copy"))
    for d in dirs:
        p = os.path.join(d, "screens.toml")
        if os.path.exists(p):
            with open(p, "rb") as f:
                return tomllib.load(f)
    raise FileNotFoundError("screens.toml")


def run(install=None):
    import libcalamares  # only exists inside a Calamares run
    gs = libcalamares.globalstorage
    words = load_words(libcalamares.job.working_path)
    choice = read_choice()
    mode = choice.get("mode")
    if mode == "try":
        return None  # nothing to install
    if mode not in MODES:
        return failure_for(1, words)
    target = None
    if mode == "advanced":
        target = gs.value("rootMountPoint") if gs.contains("rootMountPoint") else None
        if not target_ok(target):
            libcalamares.utils.warning("pikko-job: rootMountPoint is not a mount point")
            return failure_for(1, words)
    password = None
    if gs.contains("password"):
        password = libcalamares.utils.obscure(gs.value("password"))
    answers = answers_from(gs)
    answers["drivers"] = choice.get("drivers") == "true"
    # "Get test builds (for testing Plutos)": off unless the box was ticked.
    answers["testing"] = choice.get("testing") == "true"
    payload = payload_for(choice, answers, password)
    stages = stages_for(mode)
    for i, stage in enumerate(stages):
        libcalamares.job.setprogress(i / len(stages))
        libcalamares.utils.debug("pikko-job: stage " + stage)
        res = (install or run_stage)(argv_for(stage, mode, target), payload)
        code, line = res if isinstance(res, tuple) else (res, None)
        if code != 0:
            libcalamares.utils.warning("pikko-job: stage %s exited %s" % (stage, code))
            return failure_for(code, words, line)
    libcalamares.job.setprogress(1.0)
    with open(DONE, "w", encoding="utf-8"):
        pass  # the launcher restarts the computer when this exists
    return None
