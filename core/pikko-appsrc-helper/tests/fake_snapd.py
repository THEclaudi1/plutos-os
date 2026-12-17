#!/usr/bin/env python3
"""A fake snapd on a unix socket, serving recorded fixtures.

usage: fake_snapd.py <socket> <fixtures-dir> <log-file> <done|error|nospace|stuck>

Every request line is appended to <log-file>. The first poll of a change says Doing, the
next says how it ended. `stuck` says Doing forever. /v2/find answers chunked, the rest
with a Content-Length, so a client has to handle both.
"""
import json, os, socketserver, sys, urllib.parse
from http.server import BaseHTTPRequestHandler

SOCK, FIX, LOG, MODE = sys.argv[1:5]
STATE = {"polls": 0, "installed": [], "last_action": None}


def fixture(name):
    with open(os.path.join(FIX, name)) as f:
        return json.load(f)


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def reply(self, obj, status=200, chunked=False):
        body = json.dumps(obj).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        if chunked:
            self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()
            for i in range(0, len(body), 100):
                part = body[i:i + 100]
                self.wfile.write(b"%x\r\n%s\r\n" % (len(part), part))
            self.wfile.write(b"0\r\n\r\n")
        else:
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    def note(self, extra=""):
        with open(LOG, "a") as f:
            f.write(f"{self.command} {self.path} {extra}".strip() + "\n")

    def do_GET(self):
        self.note()
        u = urllib.parse.urlparse(self.path)
        q = urllib.parse.parse_qs(u.query)
        if u.path == "/v2/find":
            d = fixture("snapd-find.json")
            if "name" in q:
                d["result"] = [r for r in d["result"] if r["name"] == q["name"][0]]
                if not d["result"]:
                    return self.reply({"type": "error", "status-code": 404, "result": {"message": "snap not found", "kind": "snap-not-found", "value": q["name"][0]}}, 404)
            return self.reply(d, chunked=True)
        if u.path == "/v2/snaps":
            return self.reply({"type": "sync", "status-code": 200, "result": [
                {"name": n, "title": n.title(), "type": "app", "status": "active"} for n in STATE["installed"]]})
        if u.path.startswith("/v2/changes/"):
            STATE["polls"] += 1
            done = fixture("change-done.json")
            if MODE == "stuck" or STATE["polls"] == 1:
                d = fixture("change-done.json")
                d["result"].update({"status": "Doing", "ready": False})
                d["result"]["tasks"][0].update({"status": "Doing", "progress": {"label": "", "done": 50, "total": 100}})
                d["result"]["tasks"][1].update({"status": "Do", "progress": {"label": "", "done": 0, "total": 1}})
                return self.reply(d)
            if MODE == "done":
                if STATE["last_action"] == "install":
                    STATE["installed"].append("vlc")
                elif STATE["last_action"] == "remove" and "vlc" in STATE["installed"]:
                    STATE["installed"].remove("vlc")
                return self.reply(done)
            err = fixture("change-error.json")
            if MODE == "nospace":
                err["result"]["err"] = "cannot perform the following tasks:\n- Download snap (write /var/lib/snapd/snaps/vlc.snap: no space left on device)"
                err["result"]["tasks"][0]["log"] = []
            return self.reply(err)
        self.reply({"type": "error", "status-code": 404, "result": {"message": "not found"}}, 404)

    def do_POST(self):
        n = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(n).decode()
        self.note(body)
        if self.path.startswith("/v2/snaps/"):
            STATE["polls"] = 0
            STATE["last_action"] = json.loads(body).get("action")
            return self.reply({"type": "async", "status-code": 202, "status": "Accepted", "change": "42"}, 202)
        self.reply({"type": "error", "status-code": 404, "result": {"message": "not found"}}, 404)


class S(socketserver.ThreadingMixIn, socketserver.UnixStreamServer):
    daemon_threads = True

    def get_request(self):
        r, _ = super().get_request()
        return r, ("fake", 0)


if os.path.exists(SOCK):
    os.unlink(SOCK)
S(SOCK, H).serve_forever()
