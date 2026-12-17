#!/usr/bin/env python3
"""AT-SPI driver for spike B (P5, P6). Usage:
  atspi.py dump                       JSON tree of the calamares app: role, name, states
  atspi.py state NAMEREGEX            prints enabled|disabled|missing for the first push button
  atspi.py press NAMEREGEX            do_action(0) on the first ENABLED push button; exit 1 if none
  atspi.py filltext N TEXT | fillpw N TEXT   the Nth showing plain / password entry
  atspi.py focustext N | focuspw N    give the Nth showing entry keyboard focus (then type with wtype)
  atspi.py fill INDEX TEXT            set the INDEXth showing text/password entry to TEXT
  atspi.py entries                    list the showing entries (index, role, name)
  atspi.py select NAMEREGEX           select the first list item whose name matches
Reads TEXT only from argv: it is for throwaway fixtures in this spike."""
import json
import re
import sys

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402


def app():
    desk = Atspi.get_desktop(0)
    for i in range(desk.get_child_count()):
        a = desk.get_child_at_index(i)
        if a is not None and "calamares" in (a.get_name() or "").lower():
            return a
    return None


def walk(acc, depth=0):
    if acc is None or depth > 40:
        return
    yield acc
    for i in range(acc.get_child_count()):
        yield from walk(acc.get_child_at_index(i), depth + 1)


def states(acc):
    ss = acc.get_state_set()
    return [s.value_nick for s in Atspi.StateType.__enum_values__.values() if ss.contains(s)]


def tree(acc, depth=0):
    d = {"role": acc.get_role_name(), "name": acc.get_name() or "", "states": states(acc)}
    if depth < 40:
        d["children"] = [tree(acc.get_child_at_index(i), depth + 1)
                         for i in range(acc.get_child_count()) if acc.get_child_at_index(i) is not None]
    return d


def buttons(rx):
    r = re.compile(rx, re.I)
    for n in walk(app()):
        if n.get_role_name() in ("push button", "button") and r.search(n.get_name() or ""):
            yield n


def showing_entries():
    out = []
    for n in walk(app()):
        if n.get_role_name() in ("text", "entry", "password text"):
            ss = n.get_state_set()
            if ss.contains(Atspi.StateType.SHOWING) or ss.contains(Atspi.StateType.VISIBLE):
                out.append(n)
    return out


def main():
    a = app()
    if a is None:
        print("no calamares app on the AT-SPI bus", file=sys.stderr)
        return 3
    cmd = sys.argv[1]
    if cmd == "dump":
        print(json.dumps(tree(a)))
        return 0
    if cmd == "summary":
        for n in walk(a):
            r = n.get_role_name()
            if r == "list item" or "showing" not in states(n):
                continue
            if r in ("filler", "panel", "frame", "application", "layered pane", "scroll pane", "viewport", "split pane"):
                continue
            extra = ""
            if r == "text":
                extra = " value=%r" % Atspi.Text.get_text(n, 0, -1)
            elif r == "password text":
                extra = " length=%d" % Atspi.Text.get_character_count(n)
            print("%s|%r%s|%s" % (r, n.get_name() or "", extra, ",".join(x for x in states(n) if x in ("showing", "visible", "enabled", "editable", "focused"))))
        return 0
    if cmd == "state":
        for b in buttons(sys.argv[2]):
            print("enabled" if b.get_state_set().contains(Atspi.StateType.ENABLED) else "disabled")
            return 0
        print("missing")
        return 1
    if cmd == "press":
        for b in buttons(sys.argv[2]):
            if b.get_state_set().contains(Atspi.StateType.ENABLED):
                return 0 if b.do_action(0) else 1
        return 1
    if cmd == "entries":
        for i, n in enumerate(showing_entries()):
            print(i, n.get_role_name(), repr(n.get_name()))
        return 0
    if cmd in ("focustext", "focuspw"):
        role = "text" if cmd == "focustext" else "password text"
        ents = [e for e in showing_entries() if e.get_role_name() == role]
        return 0 if ents[int(sys.argv[2])].get_component_iface().grab_focus() else 1
    if cmd in ("filltext", "fillpw"):
        role = "text" if cmd == "filltext" else "password text"
        ents = [e for e in showing_entries() if e.get_role_name() == role]
        n = ents[int(sys.argv[2])]
        return 0 if Atspi.EditableText.set_text_contents(n, sys.argv[3]) else 1
    if cmd == "fill":
        ents = showing_entries()
        n = ents[int(sys.argv[2])]
        n.grab_focus() if hasattr(n, "grab_focus") else None
        ok = Atspi.EditableText.set_text_contents(n, sys.argv[3])
        return 0 if ok else 1
    if cmd == "select":
        r = re.compile(sys.argv[2], re.I)
        for n in walk(a):
            if n.get_role_name() in ("list item", "table cell", "check box", "radio button") and r.search(n.get_name() or ""):
                if n.get_role_name() in ("check box", "radio button"):
                    return 0 if n.do_action(0) else 1
                parent = n.get_parent()
                sel = parent.get_selection_iface() if parent is not None else None
                if sel is not None:
                    return 0 if sel.select_child(n.get_index_in_parent()) else 1
        return 1
    return 2


sys.exit(main())
