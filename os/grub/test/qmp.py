#!/usr/bin/env python3
"""Tiny QMP client: qmp.py SOCKET screendump FILE | send-key KEY."""
import json
import socket
import sys


def main():
    sock_path, cmd = sys.argv[1], sys.argv[2]
    s = socket.socket(socket.AF_UNIX)
    s.settimeout(30)
    s.connect(sock_path)
    f = s.makefile("rw")
    f.readline()  # greeting

    def call(execute, args=None):
        msg = {"execute": execute}
        if args:
            msg["arguments"] = args
        f.write(json.dumps(msg) + "\n")
        f.flush()
        while True:
            line = json.loads(f.readline())
            if "return" in line or "error" in line:
                return line

    call("qmp_capabilities")
    if cmd == "screendump":
        r = call("screendump", {"filename": sys.argv[3], "format": "png"})
    elif cmd == "send-key":
        r = call("send-key", {"keys": [{"type": "qcode", "data": sys.argv[3]}]})
    else:
        sys.exit("unknown command")
    if "error" in r:
        sys.exit(json.dumps(r["error"]))


main()
