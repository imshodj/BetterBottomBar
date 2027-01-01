"""Enough of a UniFi console that runs Protect, with a certificate of its own: fake-protect.py PORT DIR.
DIR gets the certificate, the pictures (from ffmpeg) and `log`. The API key is `secret`."""
import json, os, ssl, subprocess, sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

port, d = int(sys.argv[1]), sys.argv[2]
os.makedirs(d, exist_ok=True)
run = lambda *a: subprocess.run(a, cwd=d, check=True, capture_output=True)
run("openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "k.pem", "-out", "c.pem", "-days", "2", "-subj", "/CN=unifi.local", "-addext", "subjectAltName=DNS:unifi.local")
CAMS = [("driveway", "Driveway", 200), ("garden", "Back garden", 90), ("door", "Front door", 25), ("garage", "Garage", 280), ("hall", "Hall", 50), ("shed", "Shed", 0)]
for n, (i, _, hue) in enumerate(CAMS):
    size = "960x1280" if i == "door" else "1280x720"
    # Ten frames, so that it shows whether they are fetched again.
    run("ffmpeg", "-y", "-f", "lavfi", "-i", f"testsrc2=s={size}:r=1:d=10,hue=h={hue}:s=0.55,eq=brightness=-0.1", f"{i}-%d.jpg")
cams = [{"id": i, "modelKey": "camera", "name": n, "state": "DISCONNECTED" if i == "shed" else "CONNECTED", "hasPackageCamera": False, "featureFlags": {"supportFullHdSnapshot": i != "hall"}} for i, n, _ in CAMS]
started = time.time()

class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def answer(self, code, b, kind="application/json"):
        with open(f"{d}/log", "a") as f: print(f"{time.time() - started:.2f} {code} {self.path}", file=f)
        self.send_response(code); self.send_header("Content-Type", kind); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_HEAD(self): self.answer(200, b"")
    def do_GET(self):
        if self.headers.get("X-API-KEY") != "secret": return self.answer(401, b'{"error":"Unauthorized","name":"UNAUTHORIZED"}')
        path = self.path.split("?")[0].removeprefix("/proxy/protect/integration/v1")
        if path == "/cameras": return self.answer(200, json.dumps(cams).encode())
        c = next((c for c in cams if path == f"/cameras/{c['id']}/snapshot"), None)
        if not c: return self.answer(404, b"{}")
        if c["state"] != "CONNECTED": return self.answer(503, b"{}")
        time.sleep(0.15)
        self.answer(200, open(f"{d}/{c['id']}-{int(time.time() - started) % 10 + 1}.jpg", "rb").read(), "image/jpeg")

s = ThreadingHTTPServer(("127.0.0.1", port), H)
c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(f"{d}/c.pem", f"{d}/k.pem")
s.socket = c.wrap_socket(s.socket, server_side=True, do_handshake_on_connect=False)
open(f"{d}/ready", "w").close()
s.serve_forever()
