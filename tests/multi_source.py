"""End-to-end product CLI fixtures. Only localhost; no external node, secrets or OS changes."""
from contextlib import contextmanager, ExitStack
import http.client
import json
from pathlib import Path
import signal
import socket
import socketserver
import subprocess
import sys
import tempfile
import threading
import time

LOOP = "127.0.0.1"


class NodeFixture(socketserver.StreamRequestHandler):
    def handle(self):
        self.connection.settimeout(4)
        version, n = self.rfile.read(2)
        assert version == 5 and 0 in self.rfile.read(n)
        self.wfile.write(b"\x05\x00")
        assert self.rfile.read(4) == b"\x05\x01\x00\x03"
        host = self.rfile.read(self.rfile.read(1)[0])
        assert host == b"selection.test"
        assert self.rfile.read(2) == b"\x00\x50"
        self.wfile.write(b"\x05\x00\x00\x01\x7f\x00\x00\x01\x00\x00")
        assert self.rfile.readline(4096).startswith(b"GET /selection ")
        while self.rfile.readline(4096).strip(): pass
        body = self.server.identity.encode()
        self.wfile.write(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: %d\r\n\r\n" % len(body) + body)


class Server(socketserver.ThreadingTCPServer):
    daemon_threads = True


def launch_fixture(cleanup, identity):
    s = cleanup.enter_context(Server((LOOP, 0), NodeFixture))
    s.identity = identity
    t = threading.Thread(target=s.serve_forever, daemon=True)
    t.start()
    cleanup.callback(s.shutdown)
    return s.server_address[1]


def packet(port):
    return {"name":"Twin", "type":"socks5", "server":LOOP, "port":port, "udp":False}


def write(path, nodes):
    path.write_text(json.dumps({"proxies": nodes}), encoding="utf-8")


def main():
    relay, engine = (str(Path(p).resolve()) for p in sys.argv[1:3])
    with tempfile.TemporaryDirectory() as temp, ExitStack() as cleanup:
        root = Path(temp)
        a = launch_fixture(cleanup, "source-alpha-primary")
        other = launch_fixture(cleanup, "source-alpha-other")
        b = launch_fixture(cleanup, "source-beta-primary")
        with socket.socket() as probe:
            probe.bind((LOOP, 0))
            port = probe.getsockname()[1]
        config = root / "relay.toml"
        config.write_text(f"core = {json.dumps(engine)}\nport = {port}\nproxy_domains = ['selection.test']\n")
        cli = [relay, "--config", str(config)]
        path_a, path_b = root / "private-source-a.json", root / "private-source-b.json"

        def desk(action, obj=None, expected=0):
            result = subprocess.run(cli + ["desktop", action], input=None if obj is None else json.dumps(obj),
                                    text=True, capture_output=True, timeout=8)
            assert result.returncode == expected and not result.stderr, (action, result.returncode, result.stdout)
            assert str(root) not in result.stdout and "synthetic-password" not in result.stdout
            return json.loads(result.stdout)

        def imp(id, path):
            return desk("source-import", {"source_id": id, "label": id.title(), "source": str(path)})

        def by_id(inventory, id):
            return next(s for s in inventory["sources"] if s["id"] == id)

        @contextmanager
        def relay_run():
            log = root / "engine.log"
            with log.open("w") as output:
                p = subprocess.Popen(cli + ["run"], stdout=output, stderr=output)
                try:
                    stop = time.monotonic() + 12
                    while time.monotonic() < stop:
                        assert p.poll() is None, log.read_text()
                        try:
                            with socket.create_connection((LOOP, port), timeout=0.1): break
                        except OSError: time.sleep(0.05)
                    else: raise RuntimeError("Relay listener timed out")
                    yield
                finally:
                    if p.poll() is None:
                        p.send_signal(signal.SIGINT)
                        try: p.wait(8)
                        except subprocess.TimeoutExpired:
                            p.kill()
                            p.wait()

        def observed(expected):
            with relay_run():
                conn = http.client.HTTPConnection(LOOP, port, timeout=5)
                conn.request("GET", "http://selection.test/selection")
                response = conn.getresponse()
                assert response.status == 200 and response.read().decode() == expected
                conn.close()
                print("observed selected loopback exit:", expected, flush=True)

        write(path_a, [packet(a), {"name":"synthetic-password", "password":"synthetic-password",
                                  "server":LOOP, "port":other, "type":"socks5"}])
        write(path_b, [packet(b)])
        alpha = by_id(imp("alpha", path_a), "alpha")
        snap = imp("beta", path_b)
        beta = by_id(snap, "beta")
        assert by_id(snap, "alpha") == alpha
        node_a, node_other = (n["id"] for n in alpha["nodes"])
        node_b = beta["nodes"][0]["id"]
        assert alpha["nodes"][0]["label"] == beta["nodes"][0]["label"] == "Twin"
        assert len({node_a,node_b,node_other}) == 3
        assert snap["selection"] is None
        assert desk("node-select", {"source_id":"alpha","node_id":node_b}, 1)["error"] == "node_not_found_in_source"
        pick_a = {"source_id":"alpha","node_id":node_a}
        pick_b = {"source_id":"beta","node_id":node_b}
        desk("node-select", pick_b)
        observed("source-beta-primary")
        desk("node-select", pick_a)
        observed("source-alpha-primary")
        write(path_a, [{"name":"synthetic-password","password":"synthetic-password",
                       "server":LOOP,"port":other,"type":"socks5"},
                       {"port":a,"server":LOOP,"type":"socks5","udp":False,"name":"Renamed Twin"}])
        snap = imp("alpha",path_a)
        assert [n["id"] for n in by_id(snap,"alpha")["nodes"]] == [node_other,node_a]
        assert by_id(snap,"beta") == beta and snap["selection"] == {**pick_a,"state":"available"}
        observed("source-alpha-primary")
        path_a.write_text("malformed")  # ownership and snapshots do not change on failure
        assert desk("source-import", {"source_id":"alpha","label":"Alpha","source":str(path_a)},1)["error"] == "unsupported_source_format"
        assert desk("sources") == {k:v for k,v in snap.items() if k != "skipped"}
        write(path_a, [])
        snap = imp("alpha",path_a)
        assert not by_id(snap,"alpha")["nodes"] and by_id(snap,"beta") == beta
        assert snap["selection"] == {**pick_a,"state":"missing"} and not snap["applied_live"]
        failed = subprocess.run(cli + ["run"], text=True, capture_output=True, timeout=5)
        assert failed.returncode != 0 and "selected_source_node_missing" in failed.stderr
        try:
            with socket.create_connection((LOOP, port), timeout=0.2):
                raise AssertionError("A missing selected node must not start the listener")
        except ConnectionRefusedError: pass
        desk("node-select",pick_b)
        observed("source-beta-primary")
        print("Independent sources, stable identity across reordering, and explicit removal verified.",flush=True)
        # Restore inputs with the same content only affects alpha; existing beta choice is not changed.
        write(path_a, [packet(a)])
        assert imp("alpha",path_a)["selection"] == {**pick_b,"state":"available"}

if __name__ == "__main__":
    main()
