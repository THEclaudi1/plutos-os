"""org.freedesktop.Accounts mock for the Plutos rig (python3-dbusmock template).

Start it with:  rig_mock_start_file "$RIG_DIR/accounts_mock.py" org.freedesktop.Accounts

/org/freedesktop/Accounts: ListCachedUsers, FindUserByName, FindUserById and
the signals UserAdded and UserDeleted. It starts with no users.
User objects at /org/freedesktop/Accounts/User<uid> carry, on
org.freedesktop.Accounts.User: UserName, RealName, IconFile, Locked,
SystemAccount and Uid (uint64).

Mock helper (interface org.freedesktop.DBus.Mock):
  AddUser(uid u, user_name s, real_name s, icon_file s, locked b,
          system_account b) -> o
ListCachedUsers lists every user that was added, system accounts included
(the real service lists cached users; callers filter on SystemAccount).
"""

import dbus

from dbusmock import MOCK_IFACE, mockobject

BUS_NAME = "org.freedesktop.Accounts"
MAIN_OBJ = "/org/freedesktop/Accounts"
MAIN_IFACE = "org.freedesktop.Accounts"
USER_IFACE = "org.freedesktop.Accounts.User"
USER_PREFIX = "/org/freedesktop/Accounts/User"
SYSTEM_BUS = True


def load(mock, parameters):
    pass


def _users():
    return [(p, o) for p, o in sorted(mockobject.objects.items()) if p.startswith(USER_PREFIX)]


@dbus.service.method(MAIN_IFACE, in_signature="", out_signature="ao")
def ListCachedUsers(self):
    return [dbus.ObjectPath(p) for p, _ in _users()]


@dbus.service.method(MAIN_IFACE, in_signature="s", out_signature="o")
def FindUserByName(self, name):
    for p, o in _users():
        if o.Get(USER_IFACE, "UserName") == name:
            return dbus.ObjectPath(p)
    raise dbus.exceptions.DBusException(
        f"Failed to look up user with name {name}.", name="org.freedesktop.Accounts.Error.Failed"
    )


@dbus.service.method(MAIN_IFACE, in_signature="x", out_signature="o")
def FindUserById(self, uid):
    path = f"{USER_PREFIX}{int(uid)}"
    if path not in mockobject.objects:
        raise dbus.exceptions.DBusException(
            f"Failed to look up user with uid {int(uid)}.", name="org.freedesktop.Accounts.Error.Failed"
        )
    return dbus.ObjectPath(path)


@dbus.service.signal(MAIN_IFACE, signature="o")
def UserAdded(self, user):
    """Declared for introspection."""


@dbus.service.signal(MAIN_IFACE, signature="o")
def UserDeleted(self, user):
    """Declared for introspection."""


@dbus.service.method(MOCK_IFACE, in_signature="usssbb", out_signature="o")
def AddUser(self, uid, user_name, real_name, icon_file, locked, system_account):
    path = f"{USER_PREFIX}{int(uid)}"
    if path in mockobject.objects:
        raise dbus.exceptions.DBusException(f"User {int(uid)} already exists", name=MOCK_IFACE + ".UserExists")
    self.AddObject(
        path,
        USER_IFACE,
        {
            "Uid": dbus.UInt64(int(uid)),
            "UserName": user_name,
            "RealName": real_name,
            "IconFile": icon_file,
            "Locked": bool(locked),
            "SystemAccount": bool(system_account),
        },
        [],
    )
    self.EmitSignal(MAIN_IFACE, "UserAdded", "o", [dbus.ObjectPath(path)])
    return dbus.ObjectPath(path)
