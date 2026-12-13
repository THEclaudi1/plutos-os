#!/usr/bin/env python3
"""Maps and closes GTK 4 windows in a loop, for the compositor's animation tests.

  winloop.py --count N [--app-id ID] [--log FILE]

Opens N windows one after another, each closed a little after it maps. The
time a window stays up cycles through 0, 40, 120 and 260 ms and the pause
before the next one through 0, 30 and 80 ms, so a window is closed before its
open animation has finished as well as after it. Prints `done N` and exits.
"""
import argparse
import sys

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import GLib, Gtk  # noqa: E402

STAY_MS = (0, 40, 120, 260)
PAUSE_MS = (0, 30, 80)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--count", type=int, required=True)
    p.add_argument("--app-id", default="org.pikkoos.CcLoop")
    a = p.parse_args()

    app = Gtk.Application(application_id=a.app_id)
    state = {"i": 0}

    def next_window():
        i = state["i"]
        if i >= a.count:
            print(f"done {a.count}", flush=True)
            app.quit()
            return False
        state["i"] = i + 1
        win = Gtk.Window(application=app, title=f"loop {i}")
        win.set_default_size(320, 200)
        closed = {"v": False}

        def close_it():
            if not closed["v"]:
                closed["v"] = True
                win.destroy()
                GLib.timeout_add(PAUSE_MS[i % len(PAUSE_MS)], next_window)
            return False

        win.connect("map", lambda _w: GLib.timeout_add(STAY_MS[i % len(STAY_MS)], close_it))
        # A window that never maps must not stall the loop.
        GLib.timeout_add(3000, close_it)
        win.present()
        return False

    def on_activate(_app):
        app.hold()
        GLib.idle_add(next_window)

    app.connect("activate", on_activate)
    return app.run(None)


if __name__ == "__main__":
    sys.exit(main())
