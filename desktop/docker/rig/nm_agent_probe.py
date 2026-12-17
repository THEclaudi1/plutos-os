"""NetworkManager's side of the secret-agent protocol, for rig tests.

A python3-dbusmock template loaded INTO the running `networkmanager` mock
(org.freedesktop.DBus.Mock.AddTemplate on /org/freedesktop), so everything
it sends comes from the connection that owns org.freedesktop.NetworkManager,
as NetworkManager's own calls do:

  - /org/freedesktop/NetworkManager/AgentManager
    (org.freedesktop.NetworkManager.AgentManager): Register,
    RegisterWithCapabilities and Unregister, recorded with the caller's
    unique name.
  - Every AddAndActivateConnection the mock answers is followed by a
    GetSecrets for the access point's 802-11-wireless-security setting to
    the latest registered agent, flags ALLOW_INTERACTION, as NetworkManager
    asks when a secured network has no password yet.
  - /org/pikkoos/NmAgentProbe (org.pikkoos.NmAgentProbe), for the test:
      State() -> s          JSON: agents, registrations, activations,
                            requests (status, error, secrets, whether the
                            agent's name vanished while it was pending)
      Ask(o ap, u flags) -> u   a GetSecrets for that access point
      Cancel(u id)          CancelGetSecrets for that request

Test-only: secrets the agent returns are kept in memory to be checked.
"""

# SPDX-License-Identifier: Apache-2.0

import json
import uuid

import dbus
import dbus.service
import dbusmock
from gi.repository import GLib

AGENT_MANAGER_PATH = "/org/freedesktop/NetworkManager/AgentManager"
AGENT_MANAGER_IFACE = "org.freedesktop.NetworkManager.AgentManager"
AGENT_PATH = "/org/freedesktop/NetworkManager/SecretAgent"
AGENT_IFACE = "org.freedesktop.NetworkManager.SecretAgent"
PROBE_PATH = "/org/pikkoos/NmAgentProbe"
PROBE_IFACE = "org.pikkoos.NmAgentProbe"
MANAGER_OBJ = "/org/freedesktop/NetworkManager"
AP_IFACE = "org.freedesktop.NetworkManager.AccessPoint"
ALLOW_INTERACTION = 0x1


def plain(value):
    """dbus types as JSON: byte arrays as lists of ints."""
    if isinstance(value, (bytes, bytearray)):
        return list(value)
    if isinstance(value, dict):
        return {str(k): plain(v) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [plain(v) for v in value]
    if isinstance(value, bool):
        return bool(value)
    if isinstance(value, int):
        return int(value)
    return str(value)


class Plain(dbus.service.Object):
    """A plain dbus-python object inside the mock: dbusmock's method lookup
    looks in `methods` first, finds nothing, then uses dbus-python's own."""

    methods = {}
    interface = ""


class Probe(Plain):
    def __init__(self, conn):
        super().__init__(conn, PROBE_PATH)
        self.conn = conn
        self.agents = []  # {"name", "identifier", "capabilities"} in order
        self.registrations = 0
        self.unregistrations = 0
        self.activations = []  # the settings the shell sent
        self.requests = []
        self.watches = {}

    # -------------------------------------------------- the agent manager

    def registered(self, sender, identifier, capabilities):
        self.registrations += 1
        self.agents = [a for a in self.agents if a["name"] != sender]
        self.agents.append({"name": str(sender), "identifier": str(identifier), "capabilities": int(capabilities)})
        if sender not in self.watches:
            self.watches[sender] = self.conn.add_signal_receiver(
                lambda name, old, new: self.owner_changed(name, new),
                "NameOwnerChanged",
                "org.freedesktop.DBus",
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                arg0=sender,
            )

    def unregistered(self, sender):
        self.unregistrations += 1
        self.agents = [a for a in self.agents if a["name"] != sender]

    def owner_changed(self, name, new):
        if new:
            return
        self.agents = [a for a in self.agents if a["name"] != name]
        for r in self.requests:
            if r["agent"] == name and r["status"] == "pending":
                r["agent_vanished"] = True

    # -------------------------------------------------- GetSecrets

    def ask(self, ap_path, flags, connection_path=None):
        rid = len(self.requests)
        req = {
            "id": rid,
            "agent": self.agents[-1]["name"] if self.agents else "",
            "ap": str(ap_path),
            "connection_path": connection_path or f"/org/freedesktop/NetworkManager/Settings/probe{rid}",
            "setting": "802-11-wireless-security",
            "flags": int(flags),
            "status": "pending",
            "error": "",
            "secrets": {},
            "agent_vanished": False,
        }
        self.requests.append(req)
        if not req["agent"]:
            req["status"] = "error"
            req["error"] = "no agent registered"
            return rid
        ssid = dbusmock.get_object(ap_path).Get(AP_IFACE, "Ssid")
        connection = {
            "connection": {
                "id": dbus.String("probe"),
                "uuid": dbus.String(str(uuid.uuid4())),
                "type": dbus.String("802-11-wireless"),
            },
            "802-11-wireless": {
                "ssid": dbus.ByteArray(bytes(ssid)),
                "mode": dbus.String("infrastructure"),
                "security": dbus.String("802-11-wireless-security"),
            },
            "802-11-wireless-security": {"key-mgmt": dbus.String("wpa-psk")},
        }

        def done(secrets):
            req["status"] = "ok"
            req["secrets"] = plain(secrets)

        def failed(e):
            req["status"] = "error"
            req["error"] = e.get_dbus_name() or str(e)

        self.conn.call_async(
            req["agent"],
            AGENT_PATH,
            AGENT_IFACE,
            "GetSecrets",
            "a{sa{sv}}osasu",
            (
                dbus.Dictionary(connection, signature="sa{sv}"),
                dbus.ObjectPath(req["connection_path"]),
                req["setting"],
                dbus.Array([], signature="s"),
                dbus.UInt32(flags),
            ),
            done,
            failed,
            timeout=600,
        )
        return rid

    @dbus.service.method(PROBE_IFACE, in_signature="", out_signature="s")
    def State(self):
        return json.dumps(
            {
                "agents": self.agents,
                "registrations": self.registrations,
                "unregistrations": self.unregistrations,
                "activations": self.activations,
                "requests": self.requests,
            }
        )

    @dbus.service.method(PROBE_IFACE, in_signature="ou", out_signature="u")
    def Ask(self, ap_path, flags):
        return self.ask(ap_path, flags)

    @dbus.service.method(PROBE_IFACE, in_signature="u", out_signature="")
    def Cancel(self, rid):
        req = self.requests[rid]
        self.conn.call_async(
            req["agent"],
            AGENT_PATH,
            AGENT_IFACE,
            "CancelGetSecrets",
            "os",
            (dbus.ObjectPath(req["connection_path"]), req["setting"]),
            lambda: None,
            lambda e: None,
        )


class AgentManager(Plain):
    def __init__(self, conn, probe):
        super().__init__(conn, AGENT_MANAGER_PATH)
        self.probe = probe

    @dbus.service.method(AGENT_MANAGER_IFACE, in_signature="s", out_signature="", sender_keyword="sender")
    def Register(self, identifier, sender=None):
        self.probe.registered(sender, identifier, 0)

    @dbus.service.method(AGENT_MANAGER_IFACE, in_signature="su", out_signature="", sender_keyword="sender")
    def RegisterWithCapabilities(self, identifier, capabilities, sender=None):
        self.probe.registered(sender, identifier, capabilities)

    @dbus.service.method(AGENT_MANAGER_IFACE, in_signature="", out_signature="", sender_keyword="sender")
    def Unregister(self, sender=None):
        self.probe.unregistered(sender)


def load(mock, _parameters):
    conn = mock.connection
    probe = Probe(conn)
    mock.nm_agent_probe = (probe, AgentManager(conn, probe))

    # After the mock adds and activates a connection for an access point,
    # NetworkManager would find it has no password and ask the agent.
    nm = dbusmock.get_object(MANAGER_OBJ)
    add_and_activate = nm.add_and_activate_connection

    def add_and_activate_then_ask(self, conn_conf, dev, ap):
        probe.activations.append(plain(conn_conf))
        ret = add_and_activate(self, conn_conf, dev, ap)
        conn_path = str(ret[0])

        def ask_now():
            probe.ask(ap, ALLOW_INTERACTION, conn_path)
            return False

        GLib.idle_add(ask_now)
        return ret

    nm.add_and_activate_connection = add_and_activate_then_ask
