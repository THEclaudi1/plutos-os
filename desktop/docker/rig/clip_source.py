#!/usr/bin/python3 -I
"""A clipboard source for the rig, the way a password manager copies.

    clip_source.py TEXT LOG [--hint] [--stall]

Connects to $WAYLAND_DISPLAY (the compositor's real socket), binds data
control (ext_data_control_manager_v1, else zwlr_data_control_manager_v1)
and sets the selection to TEXT, offered as text/plain;charset=utf-8 and
text/plain, plus x-kde-passwordManagerHint with --hint (as KeePassXC marks a
secret). Each time anyone reads the selection it writes "send MIME" to LOG
(and the text to them; with --stall, nothing: the pipe is held open and
never written, like a hung app). Prints "ready" once the selection is set;
exits 0 when another selection replaces it.

The Wayland wire protocol is spoken directly (the rig has no Python
Wayland bindings): only what this needs.
"""

import array
import os
import socket
import struct
import sys

# Client object ids: new ones must come in order, none skipped.
DISPLAY, REGISTRY, SYNC, SEAT, MANAGER, SOURCE, DEVICE, SET = 1, 2, 3, 4, 5, 6, 7, 8
HINT = "x-kde-passwordManagerHint"


def u32(v):
    return struct.pack("=I", v)


def string(v):
    b = v.encode() + b"\0"
    return u32(len(b)) + b + b"\0" * (-len(b) % 4)


def parse_string(payload, off):
    (n,) = struct.unpack_from("=I", payload, off)
    text = payload[off + 4 : off + 4 + n - 1].decode()
    return text, off + 4 + ((n + 3) & ~3)


class Wayland:
    def __init__(self):
        name = os.environ.get("WAYLAND_DISPLAY", "wayland-0")
        path = name if name.startswith("/") else os.path.join(os.environ["XDG_RUNTIME_DIR"], name)
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.connect(path)
        self.buf = b""
        self.fds = []

    def send(self, obj, opcode, payload=b""):
        self.sock.sendall(u32(obj) + u32(((8 + len(payload)) << 16) | opcode) + payload)

    def messages(self):
        """The messages that came in, as (object, opcode, payload)."""
        data, anc, _, _ = self.sock.recvmsg(65536, socket.CMSG_SPACE(16 * 4))
        if not data:
            raise EOFError("the compositor closed the connection")
        for level, kind, raw in anc:
            if level == socket.SOL_SOCKET and kind == socket.SCM_RIGHTS:
                fds = array.array("i")
                fds.frombytes(raw[: len(raw) - len(raw) % fds.itemsize])
                self.fds.extend(fds)
        self.buf += data
        out = []
        while len(self.buf) >= 8:
            obj, word = struct.unpack_from("=II", self.buf)
            size = word >> 16
            if size < 8 or len(self.buf) < size:
                break
            out.append((obj, word & 0xFFFF, self.buf[8:size]))
            self.buf = self.buf[size:]
        return out


def main():
    flags = {"--hint", "--stall"}
    args = [a for a in sys.argv[1:] if a not in flags]
    stall = "--stall" in sys.argv[1:]
    held = []
    if len(args) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    text, log_path = args[0].encode(), args[1]
    mimes = ["text/plain;charset=utf-8", "text/plain"]
    if "--hint" in sys.argv[1:]:
        mimes.append(HINT)

    wl = Wayland()
    wl.send(DISPLAY, 1, u32(REGISTRY))  # wl_display.get_registry
    wl.send(DISPLAY, 0, u32(SYNC))  # wl_display.sync
    found = {}
    synced = False
    while not synced:
        for obj, op, p in wl.messages():
            if obj == REGISTRY and op == 0:  # global
                (name,) = struct.unpack_from("=I", p, 0)
                iface, off = parse_string(p, 4)
                found[iface] = name
            elif obj == SYNC and op == 0:  # done
                synced = True
            elif obj == DISPLAY and op == 0:
                raise SystemExit("protocol error")

    def bind(iface, version, new_id):
        wl.send(REGISTRY, 0, u32(found[iface]) + string(iface) + u32(version) + u32(new_id))

    manager = next(
        (m for m in ("ext_data_control_manager_v1", "zwlr_data_control_manager_v1") if m in found),
        None,
    )
    if manager is None or "wl_seat" not in found:
        print("no data control on this socket", file=sys.stderr)
        return 1
    bind("wl_seat", 1, SEAT)
    bind(manager, 1, MANAGER)
    wl.send(MANAGER, 0, u32(SOURCE))  # create_data_source
    for m in mimes:
        wl.send(SOURCE, 0, string(m))  # offer
    wl.send(MANAGER, 1, u32(DEVICE) + u32(SEAT))  # get_data_device
    wl.send(DEVICE, 0, u32(SOURCE))  # set_selection
    wl.send(DISPLAY, 0, u32(SET))  # sync: the selection is set
    with open(log_path, "a", encoding="utf-8") as log:
        while True:
            for obj, op, p in wl.messages():
                if obj == SET and op == 0:
                    print("ready", flush=True)
                elif obj == SOURCE and op == 0:  # send(mime_type, fd)
                    mime, _ = parse_string(p, 0)
                    fd = wl.fds.pop(0)
                    log.write(f"send {mime}\n")
                    log.flush()
                    if stall:
                        held.append(fd)
                        continue
                    try:
                        os.write(fd, text)
                    finally:
                        os.close(fd)
                elif obj == SOURCE and op == 1:  # cancelled
                    return 0
                elif obj == DISPLAY and op == 0:
                    raise SystemExit("protocol error")


if __name__ == "__main__":
    sys.exit(main())
