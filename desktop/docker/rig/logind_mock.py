"""org.freedesktop.login1 mock for the Plutos rig (python3-dbusmock template).

Start it with:  rig_mock_start_file "$RIG_DIR/logind_mock.py" org.freedesktop.login1

Manager (/org/freedesktop/login1): GetSession, GetUser, ListSessions,
ListInhibitors, Inhibit, ActivateSession, TerminateSession, PowerOff, Reboot,
Suspend, and the signal PrepareForSleep.

Session objects exist only at /org/freedesktop/login1/session/_<id>. The rig's
session is _3: user ubuntu (uid 1000), class user, seat seat0, local, active,
and the user's Display is that session. There is deliberately NO
session/self: real logind answers it only for a process inside the session
scope, so a caller that uses it fails here as it would from a user unit.
Session methods: SetLockedHint (changes LockedHint), Lock, Unlock, Activate,
Terminate, SetBrightness (logged as "CALL SetBrightness <path> <subsystem>
<name> <value>"); signals Lock and Unlock.

Mock helpers (interface org.freedesktop.DBus.Mock):
  AddSession(session_id s, seat s, uid u, username s, active b) -> o
  Emit(path o, name s, signature s, args av)   emit a signal on that object
                                               (e.g. PrepareForSleep on the
                                               manager, Lock on a session)

Log: every call is written to the -l file as
  <time> CALL <Method> <object path> <args>
and an Inhibit() fd that the client closes as
  <time> InhibitorClosed <what>
(dbusmock's own per-call lines, which carry no object path, stay as well.)
"""

import os

import dbus
from gi.repository import GLib

from dbusmock import MOCK_IFACE, mockobject

BUS_NAME = "org.freedesktop.login1"
MAIN_OBJ = "/org/freedesktop/login1"
MAIN_IFACE = "org.freedesktop.login1.Manager"
SESSION_IFACE = "org.freedesktop.login1.Session"
USER_IFACE = "org.freedesktop.login1.User"
SEAT_IFACE = "org.freedesktop.login1.Seat"
SYSTEM_BUS = True

SESSION_PREFIX = "/org/freedesktop/login1/session/"
USER_PREFIX = "/org/freedesktop/login1/user/"
SEAT_PREFIX = "/org/freedesktop/login1/seat/"

RIG_SESSION_ID = "3"
RIG_UID = 1000
RIG_USER = "ubuntu"
RIG_SEAT = "seat0"


def _fmt(args):
    return " ".join(str(a).lower() if isinstance(a, bool) else str(a) for a in args)


def _call_log(obj, method, *args):
    obj.log(f"CALL {method} {obj.path} {_fmt(args)}".rstrip())


def session_path(session_id):
    return SESSION_PREFIX + "_" + str(session_id)


def user_path(uid):
    return USER_PREFIX + "_" + str(int(uid))


def _no_such(kind, what):
    return dbus.exceptions.DBusException(
        f"No {kind} '{what}' known", name=f"org.freedesktop.login1.NoSuch{kind}"
    )


def _deny_power():
    """A test makes logind refuse PowerOff, Reboot and Suspend (other people
    signed in, an inhibitor) by creating /etc/pikko-test/power-deny."""
    if os.path.exists("/etc/pikko-test/power-deny"):
        raise dbus.exceptions.DBusException(
            "Access denied (a rig test asked for it)", name="org.freedesktop.DBus.Error.AccessDenied"
        )


def load(mock, parameters):
    mock.AddProperties(
        MAIN_IFACE,
        dbus.Dictionary(
            {
                "IdleHint": False,
                "PreparingForShutdown": False,
                "PreparingForSleep": False,
            },
            signature="sv",
        ),
    )
    mock.AddSession(RIG_SESSION_ID, RIG_SEAT, dbus.UInt32(RIG_UID), RIG_USER, True)


@dbus.service.method(MAIN_IFACE, in_signature="s", out_signature="o")
def GetSession(self, session_id):
    _call_log(self, "GetSession", session_id)
    path = session_path(session_id)
    if path not in mockobject.objects:
        raise _no_such("Session", session_id)
    return dbus.ObjectPath(path)


@dbus.service.method(MAIN_IFACE, in_signature="u", out_signature="o")
def GetUser(self, uid):
    _call_log(self, "GetUser", int(uid))
    path = user_path(uid)
    if path not in mockobject.objects:
        raise _no_such("User", uid)
    return dbus.ObjectPath(path)


@dbus.service.method(MAIN_IFACE, in_signature="", out_signature="a(susso)")
def ListSessions(self):
    _call_log(self, "ListSessions")
    out = []
    for path, obj in sorted(mockobject.objects.items()):
        if path.startswith(SESSION_PREFIX):
            sid = obj.Get(SESSION_IFACE, "Id")
            uid = obj.Get(SESSION_IFACE, "User")[0]
            name = obj.Get(SESSION_IFACE, "Name")
            seat = obj.Get(SESSION_IFACE, "Seat")[0]
            out.append((sid, uid, name, seat, dbus.ObjectPath(path)))
    return out


@dbus.service.method(MAIN_IFACE, in_signature="", out_signature="a(ssssuu)")
def ListInhibitors(self):
    _call_log(self, "ListInhibitors")
    return [tuple(i) for i in getattr(mockobject, "pikko_inhibitors", [])]


@dbus.service.method(MAIN_IFACE, in_signature="ssss", out_signature="h")
def Inhibit(self, what, who, why, mode):
    _call_log(self, "Inhibit", what, who, why, mode)
    if not hasattr(mockobject, "pikko_inhibitors"):
        mockobject.pikko_inhibitors = []
    inhibitor = (what, who, why, mode, dbus.UInt32(RIG_UID), dbus.UInt32(os.getpid()))
    mockobject.pikko_inhibitors.append(inhibitor)

    fd_r, fd_w = os.pipe()

    def closed(fd, _cond):
        os.close(fd)
        mockobject.pikko_inhibitors.remove(inhibitor)
        self.log(f"InhibitorClosed {what}")
        return False

    # The read end is ours; the client holds the write end. HUP means every
    # copy of the write end is gone, so the client closed (or died).
    GLib.unix_fd_add_full(GLib.PRIORITY_HIGH, fd_r, GLib.IO_HUP, closed)
    # Our own copy of the write end goes once the reply carried the fd.
    GLib.timeout_add(500, lambda: (os.close(fd_w), False)[1])
    return fd_w


@dbus.service.method(MAIN_IFACE, in_signature="s", out_signature="")
def ActivateSession(self, session_id):
    _call_log(self, "ActivateSession", session_id)


@dbus.service.method(MAIN_IFACE, in_signature="s", out_signature="")
def TerminateSession(self, session_id):
    _call_log(self, "TerminateSession", session_id)


@dbus.service.method(MAIN_IFACE, in_signature="b", out_signature="")
def PowerOff(self, interactive):
    _call_log(self, "PowerOff", bool(interactive))
    _deny_power()


@dbus.service.method(MAIN_IFACE, in_signature="b", out_signature="")
def Reboot(self, interactive):
    _call_log(self, "Reboot", bool(interactive))
    _deny_power()


@dbus.service.method(MAIN_IFACE, in_signature="b", out_signature="")
def Suspend(self, interactive):
    _call_log(self, "Suspend", bool(interactive))
    _deny_power()


@dbus.service.signal(MAIN_IFACE, signature="b")
def PrepareForSleep(self, active):
    """Declared so introspection lists it; emit with Emit()."""


@dbus.service.method(MOCK_IFACE, in_signature="ssusb", out_signature="s")
def AddSession(self, session_id, seat, uid, username, active):
    """Add a session (and its seat and user when they are new)."""
    uid = int(uid)
    seat_path = SEAT_PREFIX + seat
    if seat_path not in mockobject.objects:
        self.AddObject(
            seat_path,
            SEAT_IFACE,
            {
                "Id": seat,
                "Sessions": dbus.Array([], signature="(so)"),
                "ActiveSession": ("", dbus.ObjectPath("/")),
                "CanGraphical": True,
                "CanMultiSession": True,
                "IdleHint": False,
            },
            [],
        )
    upath = user_path(uid)
    if upath not in mockobject.objects:
        self.AddObject(
            upath,
            USER_IFACE,
            {
                "UID": dbus.UInt32(uid),
                "GID": dbus.UInt32(uid),
                "Name": username,
                "State": "active" if active else "online",
                "Display": ("", dbus.ObjectPath("/")),
                "Sessions": dbus.Array([], signature="(so)"),
                "RuntimePath": f"/run/user/{uid}",
                "IdleHint": False,
            },
            [],
        )
    spath = session_path(session_id)
    if spath in mockobject.objects:
        raise dbus.exceptions.DBusException(
            f"Session {session_id} already exists", name=MOCK_IFACE + ".SessionExists"
        )
    self.AddObject(
        spath,
        SESSION_IFACE,
        {
            "Id": str(session_id),
            "Name": username,
            "User": (dbus.UInt32(uid), dbus.ObjectPath(upath)),
            "Seat": (seat, dbus.ObjectPath(seat_path)),
            "Class": "user",
            "Type": "wayland",
            "Remote": False,
            "State": "active" if active else "online",
            "Active": bool(active),
            "LockedHint": False,
            "IdleHint": False,
            "VTNr": dbus.UInt32(1),
            "Leader": dbus.UInt32(1),
        },
        [
            ("SetLockedHint", "b", "", 'self.log("CALL SetLockedHint " + self.path + " " + str(bool(args[0])).lower()); self.UpdateProperties("org.freedesktop.login1.Session", {"LockedHint": args[0]})'),
            ("Lock", "", "", 'self.log("CALL Lock " + self.path); self.EmitSignal("", "Lock", "", [])'),
            ("Unlock", "", "", 'self.log("CALL Unlock " + self.path); self.EmitSignal("", "Unlock", "", [])'),
            ("Activate", "", "", 'self.log("CALL Activate " + self.path)'),
            ("Terminate", "", "", 'self.log("CALL Terminate " + self.path)'),
            ("SetBrightness", "ssu", "", 'self.log("CALL SetBrightness " + self.path + " " + str(args[0]) + " " + str(args[1]) + " " + str(int(args[2])))'),
        ],
    )
    # Link the session into its seat and user; the user's Display is the first one.
    for path, iface in ((seat_path, SEAT_IFACE), (upath, USER_IFACE)):
        obj = mockobject.objects[path]
        sessions = list(obj.Get(iface, "Sessions"))
        sessions.append((str(session_id), dbus.ObjectPath(spath)))
        obj.Set(iface, "Sessions", dbus.Array(sessions, signature="(so)"))
    seat_obj = mockobject.objects[seat_path]
    if active:
        seat_obj.Set(SEAT_IFACE, "ActiveSession", (str(session_id), dbus.ObjectPath(spath)))
    user_obj = mockobject.objects[upath]
    if user_obj.Get(USER_IFACE, "Display")[0] == "":
        user_obj.Set(USER_IFACE, "Display", (str(session_id), dbus.ObjectPath(spath)))
    return spath


@dbus.service.method(MOCK_IFACE, in_signature="ossav", out_signature="")
def Emit(self, path, name, signature, args):
    """Emit signal NAME on the object at PATH (the manager or a session)."""
    obj = mockobject.objects[str(path)]
    iface = SESSION_IFACE if str(path).startswith(SESSION_PREFIX) else MAIN_IFACE
    obj.EmitSignal(iface, str(name), str(signature), list(args))
