"""Synthetic loopback HTTP fixture; not a Telegram semantic oracle."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import sys
import threading


class Fixture(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_POST(self):
        try:
            length = int(self.headers.get("Content-Length", "0"))
            if not 0 < length <= 4096:
                raise ValueError("unexpected body length")
            payload = json.loads(self.rfile.read(length))
            # Bot API method names are case-insensitive.
            assert self.path.rsplit("/", 1)[-1].lower() == "sendchataction"
            assert payload["chat_id"] == 1
            assert payload["action"] == "typing"
        except (ValueError, KeyError, AssertionError, TypeError):
            body = b'{"ok":false,"error_code":400,"description":"fixture mismatch"}'
            self.send_response(400)
        else:
            body = b'{"ok":true,"result":true}'
            self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        try:
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def log_message(self, *_):
        pass


with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
    server.daemon_threads = True
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    print(f"127.0.0.1:{server.server_port}", flush=True)
    sys.stdin.read()
    server.shutdown()
    thread.join()
