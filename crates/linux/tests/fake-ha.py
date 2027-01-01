"""Enough of Home Assistant's REST interface to click on: fake-ha.py PORT LOG. The token is `secret`."""
import json, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

S = {i: {"entity_id": i, "state": s, "attributes": a} for i, s, a in [
    ("light.desk", "on", {"friendly_name": "Desk", "brightness": 128, "supported_color_modes": ["brightness"]}),
    ("switch.fan", "off", {"friendly_name": "Fan", "icon": "mdi:fan"}),
    ("sensor.outside", "-4.26", {"friendly_name": "Outside", "unit_of_measurement": "°C", "device_class": "temperature"}),
    ("lock.front", "locked", {"friendly_name": "Front door"}),
    ("scene.movie", "scening", {"friendly_name": "Movie", "icon": "mdi:made-up-name"}),
]}

class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def answer(self, code, v):
        b = json.dumps(v).encode()
        self.send_response(code); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def ok(self):
        if self.headers.get("Authorization") == "Bearer secret": return True
        self.answer(401, {}); return False
    def do_GET(self):
        if not self.ok(): return
        if self.path == "/api/states": return self.answer(200, list(S.values()))
        s = S.get(self.path.removeprefix("/api/states/"))
        self.answer(200 if s else 404, s or {})
    def do_POST(self):
        d = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if not self.ok(): return
        what = self.path.removeprefix("/api/services/"); s = S[d["entity_id"]]
        with open(sys.argv[2], "a") as f: print(what, json.dumps(d), file=f)
        if what.endswith("toggle"): s["state"] = "off" if s["state"] == "on" else "on"
        elif what == "light/turn_on": s["state"] = "on"; s["attributes"]["brightness"] = round(d.get("brightness_pct", 100) * 2.55)
        elif what == "lock/unlock": s["state"] = "unlocked"
        elif what == "lock/lock": s["state"] = "locked"
        self.answer(200, [])

ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
