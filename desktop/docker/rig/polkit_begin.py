#!/usr/bin/python3 -I
"""Plays polkitd for the agent: calls BeginAuthentication on it (system bus).

  polkit_begin.py AGENT_BUS_NAME COOKIE MESSAGE UID [UID…]

AGENT_BUS_NAME is the agent connection's unique name. Each UID becomes a
unix-user identity, in the order given. The agent's object path is fixed.
Prints OK when the call returns, or the D-Bus error name when it fails, and
exits 0 either way (the caller checks the word). The cookie is the test's own
throwaway value.
"""

import sys

import dbus

AGENT_PATH = "/org/pikkoos/PolicyKit1/AuthenticationAgent"
AGENT_IFACE = "org.freedesktop.PolicyKit1.AuthenticationAgent"


def main(argv):
    if len(argv) < 5:
        print("usage: polkit_begin.py AGENT_BUS_NAME COOKIE MESSAGE UID [UID…]", file=sys.stderr)
        return 2
    name, cookie, message = argv[1:4]
    identities = dbus.Array(
        [
            dbus.Struct(
                ("unix-user", dbus.Dictionary({"uid": dbus.UInt32(int(u))}, signature="sv")),
                signature="sa{sv}",
            )
            for u in argv[4:]
        ],
        signature="(sa{sv})",
    )
    agent = dbus.SystemBus().get_object(name, AGENT_PATH)
    try:
        agent.BeginAuthentication(
            "org.pikkoos.test.action",
            message,
            "dialog-password",
            dbus.Dictionary({"polkit.caller-pid": "4242"}, signature="ss"),
            cookie,
            identities,
            dbus_interface=AGENT_IFACE,
            timeout=30,
        )
    except dbus.exceptions.DBusException as e:
        print(e.get_dbus_name())
        return 0
    print("OK")
    return 0


sys.exit(main(sys.argv))
