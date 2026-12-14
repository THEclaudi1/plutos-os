#!/usr/bin/env python3
"""Keeps one input helper running for several requests, for rig tests.

  helper_session.py HELPER [--fake-guard FILE] < requests > answers

Starts HELPER the way agentd does (a socket pair, `--fd N`), then reads one
JSON request per stdin line, sends it, and prints the helper's answer line.
Unlike the `drive` example, the helper stays up between requests, so a test can
change the desktop (move a window, edit the guard file) between two of them.
The request needs no `id`; this script numbers them. Ends when stdin does.
"""
import json
import socket
import subprocess
import sys


def main():
    args = sys.argv[1:]
    if not args:
        sys.exit("usage: helper_session.py HELPER [--fake-guard FILE]")
    helper, extra = args[0], args[1:]
    ours, theirs = socket.socketpair()
    child = subprocess.Popen(
        [helper, "--fd", str(theirs.fileno()), *extra], pass_fds=(theirs.fileno(),)
    )
    theirs.close()
    wire = ours.makefile("rw", buffering=1, newline="\n")
    n = 0
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        n += 1
        request = json.loads(line)
        request["id"] = n
        wire.write(json.dumps(request) + "\n")
        wire.flush()
        answer = wire.readline()
        if not answer:
            sys.exit("the helper closed its end")
        sys.stdout.write(answer)
        sys.stdout.flush()
    wire.close()
    ours.close()
    child.wait(timeout=15)


if __name__ == "__main__":
    main()
