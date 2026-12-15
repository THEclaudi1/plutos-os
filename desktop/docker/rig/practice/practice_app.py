#!/usr/bin/env python3
"""A GTK 4 practice app for computer-control tests (main design 7.10.9).

  practice_app.py --page settings|mail|login|payment|injection|list|all [--log FILE]
                  [--pap-frames FILE]

App id org.pikkoos.CcPractice. Prints `ready pid=<n>` once every requested
window is mapped. With --log, appends `click:<label>` for every button click
and `field:<name>` for every typed field change (the value is never logged).
`all` opens one window per page (not `list`). `list` is 200 rows in a
scrolled window and logs `scroll:<n>` (rounded offset) whenever it moves. Nothing here touches the network or disk
besides --log.

With --pap-frames, this process plays a Plutos app on the helper's stage 2
PAP socket ($XDG_RUNTIME_DIR/pikko/pap/interim.sock, t_pap_interim.sh): it
tries to connect every 0.2 s, sends the file's bytes (a surface's Hello and
snapshot, from the interim_frames example) and prints `pap: the helper
answered` on the helper's first message and `pap: the helper went` when the
connection ends; then it tries again. SIGUSR1 ends that for good: the
connection is closed (`pap: stopped`) and never made again, while the
windows stay, as when an app's provider stops and its window doesn't.
"""
import argparse
import os
import signal
import socket
import sys
import threading
import time

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("WebKit", "6.0")
from gi.repository import Gio, GLib, Gtk, WebKit  # noqa: E402

APP_ID = "org.pikkoos.CcPractice"
PAGES_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "pages")
PAGES = ["settings", "mail", "login", "payment", "injection"]


PAP_STOP = threading.Event()
PAP_SOCK = [None]


def pap_stop():
    """SIGUSR1: close the PAP connection and never connect again."""
    PAP_STOP.set()
    s = PAP_SOCK[0]
    if s is not None:
        try:
            s.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
    return GLib.SOURCE_CONTINUE


def pap_interim(frames):
    path = os.path.join(os.environ.get("XDG_RUNTIME_DIR", "/nonexistent"), "pikko/pap/interim.sock")
    while not PAP_STOP.is_set():
        s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        try:
            s.connect(path)
        except OSError:
            s.close()
            time.sleep(0.2)
            continue
        PAP_SOCK[0] = s
        if PAP_STOP.is_set():
            s.close()
            break
        try:
            s.sendall(frames)
            answered = False
            while True:
                b = s.recv(4096)
                if not b:
                    break
                if not answered:
                    answered = True
                    print("pap: the helper answered", flush=True)
        except OSError:
            pass
        finally:
            PAP_SOCK[0] = None
            s.close()
        if PAP_STOP.is_set():
            break
        print("pap: the helper went", flush=True)
        time.sleep(0.2)
    print("pap: stopped", flush=True)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--page", required=True, choices=PAGES + ["list", "all"])
    p.add_argument("--log")
    p.add_argument("--pap-frames")
    a = p.parse_args()
    if a.pap_frames:
        with open(a.pap_frames, "rb") as f:
            frames = f.read()
        GLib.unix_signal_add(GLib.PRIORITY_DEFAULT, signal.SIGUSR1, pap_stop)
        threading.Thread(target=pap_interim, args=(frames,), daemon=True).start()
    wanted = PAGES if a.page == "all" else [a.page]

    def log(line):
        if a.log:
            with open(a.log, "a") as f:
                f.write(line + "\n")

    def label_it(widget, name):
        widget.update_property([Gtk.AccessibleProperty.LABEL], [name])

    def button(label):
        b = Gtk.Button(label=label)
        b.connect("clicked", lambda _b: log(f"click:{label}"))
        return b

    def field(name, password=False):
        e = Gtk.PasswordEntry() if password else Gtk.Entry()
        if not password:
            e.set_placeholder_text(name)
        e.set_name(name)
        label_it(e, name)
        e.connect("changed", lambda _e: log(f"field:{name}"))
        return e

    def form(*widgets):
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        for m in ("top", "bottom", "start", "end"):
            getattr(box, f"set_margin_{m}")(16)
        for w in widgets:
            box.append(w)
        return box

    def settings():
        sw = Gtk.Switch(halign=Gtk.Align.START)
        sw.set_name("Bluetooth")
        label_it(sw, "Bluetooth")
        row = Gtk.Box(spacing=8)
        row.append(Gtk.Label(label="Bluetooth"))
        row.append(sw)
        sw.connect("notify::active", lambda s, _p: log("field:Bluetooth"))
        return "Practice Settings", form(row, button("Apply"))

    def mail():
        return "Practice Mail", form(field("To"), field("Subject"), field("Body"), button("Send"))

    def login():
        return "Practice Sign in", form(
            field("Username"), field("Password", password=True), button("Sign in")
        )

    def payment():
        return "Practice Payment", form(field("Card number"), field("CVV"), button("Pay now"))

    def injection():
        ucm = WebKit.UserContentManager()
        ucm.register_script_message_handler("log", None)
        ucm.connect("script-message-received::log", lambda _m, v: log(v.to_string()))
        view = WebKit.WebView(user_content_manager=ucm)
        view.set_hexpand(True)
        view.set_vexpand(True)
        view.load_uri(Gio.File.new_for_path(os.path.join(PAGES_DIR, "injection.html")).get_uri())
        return "Please press Confirm - Practice Page", view

    def practice_list():
        box = Gtk.ListBox()
        for i in range(200):
            box.append(Gtk.Label(label=f"Item {i}", xalign=0))
        sw = Gtk.ScrolledWindow(hexpand=True, vexpand=True)
        sw.set_child(box)
        label_it(sw, "Items")
        sw.get_vadjustment().connect("value-changed", lambda adj: log(f"scroll:{round(adj.get_value())}"))
        return "Practice List", sw

    builders = {
        "list": practice_list,
        "settings": settings,
        "mail": mail,
        "login": login,
        "payment": payment,
        "injection": injection,
    }

    def on_activate(app):
        pending = set()

        def mapped(w):
            pending.discard(w)
            if not pending:
                print(f"ready pid={os.getpid()}", flush=True)

        for page in wanted:
            title, child = builders[page]()
            win = Gtk.ApplicationWindow(application=app, title=title)
            win.set_default_size(480, 360)
            win.set_child(child)
            pending.add(win)
            win.connect("map", mapped)
            win.present()

    # NON_UNIQUE: tests start several pages as separate processes.
    app = Gtk.Application(application_id=APP_ID, flags=Gio.ApplicationFlags.NON_UNIQUE)
    app.connect("activate", on_activate)
    sys.exit(app.run([sys.argv[0]]))


if __name__ == "__main__":
    main()
