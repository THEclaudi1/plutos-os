# Recorded AT-SPI trees

`practice-mail.json`, `practice-login.json` and `practice-injection.json` were
recorded in the rig by `desktop/docker/rig/atspi_record.py` (run through
`desktop/docker/rig/atspi_record_all.sh`) from the practice app's pages: roles
and names as AT-SPI reports them (GTK 4 says `button`, `text`, `password text`),
window-relative extents, 480x360 windows.

Two edits by hand, on purpose:

- `practice-mail.json`: the "Send" button carries the `default` state. GTK 4
  does not report a default-button state over AT-SPI at all, and the plan's
  test (`default_button_is_the_one_marked_default`) needs one window with a
  default button. The real reader maps AT-SPI state bit 39 (IS_DEFAULT) to it.
- `hung-app.json` is `practice-mail.json` with `"unanswered": true` on the
  window: the fixture reader answers nothing for it, as a hung app.

Optional keys added by hand for the PAP bridge (`tests/pap_bridge.rs`). The
recorder doesn't write them; `FixtureAtspi` reads them only when a read asks
for detail, as the real reader does:

- `"value"`: a string is the text `Text.GetText` gives (read only for an
  `editable` node that isn't secure); a number is `Value.CurrentValue`. The
  mail fields and the sign-in page's username carry one. The sign-in page's
  password field carries `"hunter2"` on purpose: the tests check it is never
  read.
- `"accessible_id"`: `Accessible.AccessibleId`, on the "Send" and "Sign in"
  buttons (`send-btn`, `sign-in-btn`).
- `"actions"`: the names `Action.GetActions` gives (GTK 4 buttons say
  `click`, links `jump`).
- `"description"`: `Accessible.Description`.
- The state name `"secure"` marks a secure node, as `password text` does.

The `extents` map and `window_size` at the top of each file are the recorder's
`--extents` output for Tasks 27 and 29.
