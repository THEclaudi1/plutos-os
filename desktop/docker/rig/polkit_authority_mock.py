"""org.freedesktop.PolicyKit1.Authority mock for the Plutos rig (python3-dbusmock template).

Start it with:  rig_mock_start_file "$RIG_DIR/polkit_authority_mock.py" org.freedesktop.PolicyKit1
The call log is $RIG_OUT/mock-polkit_authority.calls.

Object /org/freedesktop/PolicyKit1/Authority, interface
org.freedesktop.PolicyKit1.Authority:
  RegisterAuthenticationAgent((sa{sv}) subject, s locale, s object_path)
  UnregisterAuthenticationAgent((sa{sv}) subject, s object_path)
  AuthenticationAgentResponse2(u uid, s cookie, (sa{sv}) identity)

Every call is written to the -l file as one line (dbusmock's own per-call
lines, which carry no details, stay as well):
  <time> CALL RegisterAuthenticationAgent kind=<k> session-id=<id> locale=<l> path=<p>
  <time> CALL UnregisterAuthenticationAgent kind=<k> session-id=<id> path=<p>
  <time> CALL AuthenticationAgentResponse2 uid=<u> cookie=<c> identity=<kind>:<uid>
The cookies and ids in this log are the tests' own throwaway values.
"""

import dbus

BUS_NAME = "org.freedesktop.PolicyKit1"
MAIN_OBJ = "/org/freedesktop/PolicyKit1/Authority"
# Real polkit (Authority.xml) declares the agent object path as 's', not 'o'.
MAIN_IFACE = "org.freedesktop.PolicyKit1.Authority"
SYSTEM_BUS = True


def load(mock, parameters):
    mock.AddProperties(
        MAIN_IFACE,
        dbus.Dictionary(
            {"BackendName": "pikko-rig-mock", "BackendVersion": "0", "BackendFeatures": dbus.UInt32(0)},
            signature="sv",
        ),
    )


def _subject(subject):
    kind, details = subject
    parts = [f"kind={kind}"]
    for key in sorted(details):
        parts.append(f"{key}={details[key]}")
    return " ".join(parts)


@dbus.service.method(MAIN_IFACE, in_signature="(sa{sv})ss", out_signature="")
def RegisterAuthenticationAgent(self, subject, locale, object_path):
    self.log(f"CALL RegisterAuthenticationAgent {_subject(subject)} locale={locale} path={object_path}")


@dbus.service.method(MAIN_IFACE, in_signature="(sa{sv})s", out_signature="")
def UnregisterAuthenticationAgent(self, subject, object_path):
    self.log(f"CALL UnregisterAuthenticationAgent {_subject(subject)} path={object_path}")


@dbus.service.method(MAIN_IFACE, in_signature="us(sa{sv})", out_signature="")
def AuthenticationAgentResponse2(self, uid, cookie, identity):
    kind, details = identity
    self.log(
        f"CALL AuthenticationAgentResponse2 uid={int(uid)} cookie={cookie} "
        f"identity={kind}:{int(details.get('uid', -1))}"
    )
