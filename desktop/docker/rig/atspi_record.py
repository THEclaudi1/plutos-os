#!/usr/bin/env python3
"""Record the AT-SPI tree of the practice app as JSON (computer-control Task 15).

  atspi_record.py PAGE OUT.json [--pid N] [--extents]

Run it inside the rig (rig_up done, the practice app's PAGE running, GTK_A11Y=atspi).
It dumps the practice app (with --pid, the app with that process id; else the
app named org.pikkoos.CcPractice or practice_app.py, which is the name GTK 4
gives it on the bus) as

  {"page": PAGE, "apps": [{"name": ..., "pid": N, "root": NODE}]}
  NODE = {"role", "name", "states": [...], "children": [NODE...],
          "extents": {"x","y","width","height"} | null, "default": bool}

`role` is the AT-SPI role name (Accessible.get_role_name), `states` the state
nicks with "-" as a space; the state "is-default" is recorded as "default".
`extents` are Component.GetExtents with coord type WINDOW: relative to the
window, because GTK 4 on Wayland has no usable screen coordinates.

--extents adds "extents": {NAME: {"x","y","width","height"}} for every named
widget (first of a name wins), plus "window_size" ([w, h] of the first window).
Tasks 27 and 29 read those to place clicks.
"""
import argparse
import json
import sys

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402

APP_ID = "org.pikkoos.CcPractice"
MAX_DEPTH, MAX_NODES = 64, 5000
count = 0


def state_names(acc):
    names = []
    try:
        for s in acc.get_state_set().get_states():
            nick = s.value_nick.replace("-", " ")
            names.append("default" if nick == "is default" else nick)
    except GLib.Error:
        pass
    return sorted(names)


def extents(acc):
    try:
        r = Atspi.Component.get_extents(acc, Atspi.CoordType.WINDOW)
    except GLib.Error:
        return None
    if r is None:
        return None
    return {"x": r.x, "y": r.y, "width": r.width, "height": r.height}


def node(acc, depth):
    global count
    count += 1
    states = state_names(acc)
    out = {
        "role": acc.get_role_name() or "",
        "name": acc.get_name() or "",
        "states": states,
        "extents": extents(acc),
        "default": "default" in states,
        "children": [],
    }
    if depth < MAX_DEPTH and count < MAX_NODES:
        try:
            n = acc.get_child_count()
        except GLib.Error:
            n = 0
        for i in range(n):
            try:
                c = acc.get_child_at_index(i)
            except GLib.Error:
                continue
            if c is not None:
                out["children"].append(node(c, depth + 1))
    return out


def find_app(pid):
    desktop = Atspi.get_desktop(0)
    seen = []
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if app is None:
            continue
        name = app.get_name() or ""
        seen.append(f"{name!r} pid={app.get_process_id()}")
        if pid is not None:
            if app.get_process_id() == pid:
                return app
        elif name in (APP_ID, "practice_app.py"):
            return app
    sys.exit("atspi_record: app not found; the bus has: " + ", ".join(seen))


def named_extents(root):
    found = {}

    def walk(n):
        if n["name"] and n["extents"] is not None and n["name"] not in found:
            found[n["name"]] = n["extents"]
        for c in n["children"]:
            walk(c)

    walk(root)
    return found


def main():
    p = argparse.ArgumentParser()
    p.add_argument("page")
    p.add_argument("out")
    p.add_argument("--pid", type=int)
    p.add_argument("--extents", action="store_true")
    a = p.parse_args()
    app = find_app(a.pid)
    root = node(app, 0)
    doc = {"page": a.page, "apps": [{"name": root["name"], "pid": app.get_process_id(), "root": root}]}
    if a.extents:
        doc["extents"] = named_extents(root)
        windows = [c for c in root["children"] if c["extents"]]
        if windows:
            doc["window_size"] = [windows[0]["extents"]["width"], windows[0]["extents"]["height"]]
    with open(a.out, "w") as f:
        json.dump(doc, f, indent=1, ensure_ascii=False)
        f.write("\n")


if __name__ == "__main__":
    main()
