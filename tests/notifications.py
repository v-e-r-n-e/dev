"""Run with python3 tests/notifications.py. Never contacts a live queue or sends a banner."""
import json
import pathlib
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

if sys.platform != "darwin":
    print("Dev Inbox integration needs macOS")
    sys.exit(0)

root = pathlib.Path(__file__).resolve().parents[1]
first = {"id": "q1", "status": "open", "from": "codex/demo", "topic": "layout",
         "question": "**Which**\nlayout?", "options": ["Roomy", "Dense"], "blocking": True}
second = {"id": "q2", "status": "open", "question": "Notes?", "asked": "2026-01-02"}
pending = dict(second, id="q3", asked="2026-01-03", pending={"answer": "Already done"})
rows = [second, first, pending, first, dict(second, id="../../bad"), dict(second, id="q4", status="closed")]
answers = []


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def send(self, data, mime="application/json"):
        body = data.encode() if isinstance(data, str) else json.dumps(data).encode()
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def check_headers(self):
        assert self.headers.get("X-Questions-Token") == "fixture"
        assert self.headers.get("Origin") == f"http://127.0.0.1:{self.server.server_port}"

    def do_GET(self):
        if self.path == "/":
            return self.send("{'X-Questions-Token': 'fixture'}", "text/html")
        if self.path == "/api/events":
            return self.send("event: hello\ndata: {}\n\nevent: change\ndata: {}\n\n", "text/event-stream")
        self.check_headers()
        if self.path == "/api/questions?status=open&limit=500":
            return self.send({"questions": rows})
        for q in rows:
            if self.path == "/api/questions/" + q["id"]:
                return self.send(q)
        self.send_error(404)

    def do_POST(self):
        self.check_headers()
        answers.append((self.path, json.loads(self.rfile.read(int(self.headers["Content-Length"])))))
        self.send({"ok": True})


with tempfile.TemporaryDirectory(prefix="dev-alerts-") as work:
    binary = pathlib.Path(work) / "test"
    subprocess.run(["swiftc", "-swift-version", "5", "-parse-as-library", "-module-cache-path",
                    work + "/modules", "macos/Queue.swift", "macos/Terminal.swift",
                    "tests/notifications.swift", "-o", binary], cwd=root, check=True)
    with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            subprocess.run([binary, str(server.server_port)], check=True, timeout=20, cwd=work)
        finally:
            server.shutdown()
assert answers == [("/api/questions/q1/answer", {"answer": "", "chosen": "Dense"}),
                   ("/api/questions/q2/answer", {"answer": "Ship it"})], answers
print("Dev Inbox queue, actions, stale replies, deduplication and status checks passed")
