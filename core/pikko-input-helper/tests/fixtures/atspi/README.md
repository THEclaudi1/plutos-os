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

The `extents` map and `window_size` at the top of each file are the recorder's
`--extents` output for Tasks 27 and 29.
