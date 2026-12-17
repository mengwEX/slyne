"""Local-only end-to-end smoke using a trusted installed Mihomo binary.
Run after cargo build: python3 test/mihomo-smoke.py /path/to/mihomo
"""
import http.client
import json
import os
from pathlib import Path
import signal
import socket
import socketserver
import subprocess
import sys
import tempfile
import threading
import time

class Direct(socketserver.StreamRequestHandler):
    def handle(self):
        read_request(self.rfile)
        respond(self.wfile, b"direct")

class Upstream(socketserver.StreamRequestHandler):
    def handle(self):
        request = read_request(self.rfile)
        if not request:
            return
        assert b"github.com" in request, request
        if request.startswith(b"CONNECT "):
            self.wfile.write(b"HTTP/1.1 200 Connection established\r\n\r\n")
            read_request(self.rfile)
        respond(self.wfile, b"routed-to-upstream")

def read_request(stream):
    first = stream.readline(4096)
    if first:
        for line in stream:
            if line == b"\r\n":
                break
    return first

def respond(out, body):
    out.write(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: " +
              str(len(body)).encode() + b"\r\n\r\n" + body)

def serve(handler):
    server = socketserver.ThreadingTCPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server

def fetch(port, url):
    proxy = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        proxy.request("GET", url)
        response = proxy.getresponse()
        assert response.status == 200, response.status
        return response.read()
    finally:
        proxy.close()

exe = Path("target/debug/relay-rs").resolve()
core = Path(sys.argv[1]).resolve()
with serve(Direct) as direct, serve(Upstream) as upstream, tempfile.TemporaryDirectory() as tmp:
    with socket.socket() as pick:
        pick.bind(("127.0.0.1", 0))
        port = pick.getsockname()[1]
    cfg = Path(tmp) / "test.toml"
    cfg.write_text(f"core = '{core}'\nport = {port}\n[[manual]]\ntype = 'http'\n"
                   f"server = '127.0.0.1'\nport = {upstream.server_address[1]}\n")
    base = [str(exe), "--config", str(cfg)]
    pre = json.loads(subprocess.check_output(base + ["status", "--json"]))
    assert pre["listener_reachable"] is False
    result = json.loads(subprocess.check_output(base + ["check", "--json"]))
    assert result["nodes"] == 1 and result["mode"] == "loopback" and result["ok"]
    subprocess.run(base + ["check", "--tun"], check=True)
    proc = subprocess.Popen(base + ["run"], start_new_session=True)
    try:
        for _ in range(80):
            assert proc.poll() is None
            try:
                with socket.create_connection(("127.0.0.1", port), .15):
                    break
            except OSError:
                time.sleep(.1)
        else:
            raise AssertionError("loopback listener never came up")
        assert json.loads(subprocess.check_output(base + ["status", "--json"]))["listener_reachable"]
        assert fetch(port, f"http://127.0.0.1:{direct.server_address[1]}/") == b"direct"
        assert fetch(port, "http://github.com/relay-fixture") == b"routed-to-upstream"
        output = subprocess.check_output(base + ["exec", "--", sys.executable, "-c",
            "import os; assert os.environ['HTTPS_PROXY'] == os.environ['ALL_PROXY']; print(os.environ['HTTPS_PROXY'])"], text=True)
        assert output.strip() == f"http://127.0.0.1:{port}"
        print("Mihomo loopback, local direct, developer upstream, and child-only env passed.")
    finally:
        if proc.poll() is None:
            os.killpg(proc.pid, signal.SIGINT)
            proc.wait(timeout=8)
    with socket.socket() as probe:
        assert probe.connect_ex(("127.0.0.1", port)) != 0, "listener remained after stop"
