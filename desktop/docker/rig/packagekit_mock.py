"""org.freedesktop.PackageKit mock for the Plutos rig (python3-dbusmock
template): just the offline updates the shut-down dialog uses.

Start it with:  rig_mock_start_file "$RIG_DIR/packagekit_mock.py" org.freedesktop.PackageKit

/org/freedesktop/PackageKit, interface org.freedesktop.PackageKit.Offline:
the property UpdatePrepared (true: an update is downloaded and ready) and
TriggerAction, and the methods Trigger(action) and Cancel(). Every call is
written to the -l file as
  <time> CALL <Method> <object path> <args>
"""

import dbus

from dbusmock import mockobject  # noqa: F401  (the template loader's module)

BUS_NAME = "org.freedesktop.PackageKit"
MAIN_OBJ = "/org/freedesktop/PackageKit"
MAIN_IFACE = "org.freedesktop.PackageKit"
OFFLINE_IFACE = "org.freedesktop.PackageKit.Offline"
SYSTEM_BUS = True


def load(mock, parameters):
    mock.AddProperties(MAIN_IFACE, dbus.Dictionary({"VersionMajor": dbus.UInt32(1)}, signature="sv"))
    mock.AddProperties(
        OFFLINE_IFACE,
        dbus.Dictionary({"UpdatePrepared": True, "TriggerAction": "unset"}, signature="sv"),
    )


@dbus.service.method(OFFLINE_IFACE, in_signature="s", out_signature="")
def Trigger(self, action):
    self.log(f"CALL Trigger {self.path} {action}")
    if action not in ("power-off", "reboot"):
        raise dbus.exceptions.DBusException(
            f"invalid action {action}", name="org.freedesktop.PackageKit.Offline.Error.InvalidAction"
        )
    self.Set(OFFLINE_IFACE, "TriggerAction", action)


@dbus.service.method(OFFLINE_IFACE, in_signature="", out_signature="")
def Cancel(self):
    self.log(f"CALL Cancel {self.path}")
    self.Set(OFFLINE_IFACE, "TriggerAction", "unset")
