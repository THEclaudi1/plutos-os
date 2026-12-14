#!/usr/bin/env python3
"""Reads and pokes one text field of the practice app through AT-SPI (Task 29).

  atspi_act.py text  NAME --pid N     print the field's text (nothing else)
  atspi_act.py spike NAME --pid N     call EditableText.InsertText on the field
                                      directly, print `accepted` or `refused`
                                      and, if accepted, leave the text in place

NAME is the accessible name of the field ("Subject"). The field is the first
object with that name that has the Text interface, or the first such object
below it (GTK 4 puts the text inside the entry).
"""
import argparse
import sys

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402

SPIKE_TEXT = "தமிழ்"


def app_for(pid):
    desktop = Atspi.get_desktop(0)
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if app is not None and app.get_process_id() == pid:
            return app
    sys.exit(f"atspi_act: no app with pid {pid} on the bus")


def children(acc):
    try:
        n = acc.get_child_count()
    except GLib.Error:
        return
    for i in range(n):
        try:
            c = acc.get_child_at_index(i)
        except GLib.Error:
            continue
        if c is not None:
            yield c


def descendants(acc, depth=0):
    yield acc
    if depth < 12:
        for c in children(acc):
            yield from descendants(c, depth + 1)


def find_field(root, name):
    for node in descendants(root):
        if (node.get_name() or "") != name:
            continue
        for sub in descendants(node):
            if sub.get_text_iface() is not None:
                return sub
    sys.exit(f"atspi_act: no text field named {name!r}")


def text_of(acc):
    t = acc.get_text_iface()
    return Atspi.Text.get_text(t, 0, Atspi.Text.get_character_count(t))


def main():
    p = argparse.ArgumentParser()
    p.add_argument("cmd", choices=["text", "spike"])
    p.add_argument("name")
    p.add_argument("--pid", type=int, required=True)
    a = p.parse_args()
    field = find_field(app_for(a.pid), a.name)
    if a.cmd == "text":
        sys.stdout.write(text_of(field))
        return
    editable = field.get_editable_text_iface()
    if editable is None:
        print("refused (no EditableText interface)")
        return
    try:
        ok = Atspi.EditableText.insert_text(editable, 0, SPIKE_TEXT, len(SPIKE_TEXT))
    except GLib.Error as e:
        print(f"refused ({e.message})")
        return
    print("accepted" if ok and text_of(field) == SPIKE_TEXT else "refused (call returned false or text unchanged)")


if __name__ == "__main__":
    main()
