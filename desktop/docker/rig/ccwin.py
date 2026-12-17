#!/usr/bin/env python3
"""A GTK 4 window filled with one colour, for computer-control tests.

  ccwin.py --app-id ID --title T [--colour RRGGBB] [--size WxH] [--log FILE]
           [--log-motion]

Prints `ready pid=<n>` once the window is mapped. With --log, appends one line
per pointer button and key event on the window: press:<button>,
release:<button>, key-press:<name>, key-release:<name>; with --log-motion
also `motion` for every pointer movement over the window.
"""
import argparse
import os
import sys

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Gdk", "4.0")
from gi.repository import Gdk, Gtk  # noqa: E402


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--app-id", required=True)
    p.add_argument("--title", required=True)
    p.add_argument("--colour", default="3366CC")
    p.add_argument("--size", default="400x300")
    p.add_argument("--log")
    p.add_argument("--log-motion", action="store_true")
    a = p.parse_args()
    colour = a.colour.lstrip("#").upper()
    if len(colour) != 6 or any(c not in "0123456789ABCDEF" for c in colour):
        p.error("--colour wants RRGGBB")
    try:
        width, height = (int(v) for v in a.size.lower().split("x"))
    except ValueError:
        p.error("--size wants WxH")

    def log(line):
        if a.log:
            with open(a.log, "a") as f:
                f.write(line + "\n")

    def on_activate(app):
        win = Gtk.ApplicationWindow(application=app, title=a.title)
        win.set_default_size(width, height)
        css = Gtk.CssProvider()
        css.load_from_string(f"window.ccwin {{ background: #{colour}; }}")
        Gtk.StyleContext.add_provider_for_display(
            Gdk.Display.get_default(), css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
        )
        win.add_css_class("ccwin")

        click = Gtk.GestureClick()
        click.set_button(0)  # every button
        click.connect("pressed", lambda g, n, x, y: log(f"press:{g.get_current_button()}"))
        click.connect("released", lambda g, n, x, y: log(f"release:{g.get_current_button()}"))
        win.add_controller(click)

        if a.log_motion:
            motion = Gtk.EventControllerMotion()
            motion.connect("motion", lambda c, x, y: log("motion"))
            win.add_controller(motion)

        keys = Gtk.EventControllerKey()
        keys.connect(
            "key-pressed",
            lambda c, keyval, code, state: log(f"key-press:{Gdk.keyval_name(keyval)}") or False,
        )
        keys.connect(
            "key-released",
            lambda c, keyval, code, state: log(f"key-release:{Gdk.keyval_name(keyval)}"),
        )
        win.add_controller(keys)

        def on_map(_w):
            print(f"ready pid={os.getpid()}", flush=True)

        win.connect("map", on_map)
        win.present()

    app = Gtk.Application(application_id=a.app_id)
    app.connect("activate", on_activate)
    sys.exit(app.run([sys.argv[0]]))


if __name__ == "__main__":
    main()
