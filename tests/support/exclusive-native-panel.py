"""Task-only HTTPS fixture: real sockets, no token/header/body logging."""
import http.server
import json
import pathlib
import ssl
import sys
import threading
import time

root = pathlib.Path(sys.argv[1]).resolve()
if not (root / ".exclusive-native-fixture").is_file():
    raise SystemExit("explicit task fixture directory required")
lock = threading.Lock()
observations = {"requests": 0, "unexpected": 0, "authenticated": 0}


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        control = json.loads((root / "reply.json").read_text())
        valid = self.path == "/api/v1/orbit/bootstrap"
        authenticated = (
            self.headers.get("Authorization", "").startswith("Bearer ")
            and self.headers.get("X-Orbit-Installation-Id") == control["installation_id"]
            and bool(self.headers.get("X-Orbit-Proof-Signature"))
        )
        with lock:
            observations["requests"] += 1
            observations["unexpected"] += int(not valid)
            observations["authenticated"] += int(authenticated)
            temporary = root / "observed.tmp"
            temporary.write_text(json.dumps(observations))
            temporary.replace(root / "observed.json")
        time.sleep(control.get("delay_ms", 0) / 1000)
        body = json.dumps({"data": control["body"]}).encode()
        self.send_response(200 if valid and authenticated else 403)
        self.send_header("Content-Type", "application/json")
        self.send_header("Cache-Control", "private, no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(root / "certificate.pem", root / "key.pem")
server.socket = context.wrap_socket(server.socket, server_side=True)
print(server.server_port, flush=True)
server.serve_forever()
