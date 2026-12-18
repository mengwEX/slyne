"""Integration: opt-in live selector in a real Relay/Mihomo session, loopback-only."""
import argparse
import contextlib
import json
import os
from pathlib import Path
import signal
import socket
import socketserver
import subprocess
import tempfile
import threading
import time

LOOP = "127.0.0.1"
SELECTOR_HOST = "relay-node-fixture.test"


class Fixture(socketserver.ThreadingTCPServer):
    daemon_threads = True

    def __init__(self, handler, tag, target_port=0):
        super().__init__((LOOP, 0), handler)
        self.tag = tag
        self.target_port = target_port
        self.lock = threading.Lock()
        self.attempts = 0
        self.reject = threading.Event()
        self.rejected = threading.Event()
        self.bad = threading.Event()

    def count(self):
        with self.lock:
            return self.attempts

    def hit(self):
        with self.lock:
            self.attempts += 1

    def handle_error(self, request, address):
        self.bad.set()
        super().handle_error(request, address)


def echo(f, tag):
    while line := f.rfile.readline(2048):
        f.wfile.write(tag.encode() + b":" + line)
        f.wfile.flush()


class Direct(socketserver.StreamRequestHandler):
    def handle(self):
        self.connection.settimeout(6)
        self.server.hit()
        try:
            echo(self, self.server.tag)
        except (OSError, TimeoutError):
            pass


class Socks(socketserver.StreamRequestHandler):
    allowed_hosts = (SELECTOR_HOST.encode(),)

    def exact(self, n):
        data = self.rfile.read(n)
        assert len(data) == n, "truncated fixture SOCKS message"
        return data

    def handle(self):
        self.connection.settimeout(8)
        ver, count = self.exact(2)
        assert ver == 5 and 0 in self.exact(count)
        self.wfile.write(b"\x05\x00")
        assert self.exact(4) == b"\x05\x01\x00\x03", "expect requested hostname, not an arbitrary IP"
        assert self.exact(self.exact(1)[0]) in self.allowed_hosts
        assert int.from_bytes(self.exact(2), "big") == self.server.target_port
        self.server.hit()
        if self.server.reject.is_set():
            self.wfile.write(b"\x05\x05\x00\x01\x7f\x00\x00\x01\x00\x00")
            self.server.rejected.set()
            return
        self.wfile.write(b"\x05\x00\x00\x01\x7f\x00\x00\x01\x00\x00")
        try:
            echo(self, self.server.tag)
        except (OSError, TimeoutError):
            pass


def serving(stack, handler, tag, target_port=0):
    s = stack.enter_context(Fixture(handler, tag, target_port))
    threading.Thread(target=s.serve_forever, daemon=True, kwargs={"poll_interval": .05}).start()
    stack.callback(s.shutdown)
    return s


def local_port():
    with socket.socket() as s:
        s.bind((LOOP, 0))
        return s.getsockname()[1]


class Flow:
    def __init__(self, listen, host, target):
        self.socket = socket.create_connection((LOOP, listen), timeout=3)
        self.stream = self.socket.makefile("rwb")
        self.authority = f"{host}:{target}"

    def open(self):
        self.stream.write(f"CONNECT {self.authority} HTTP/1.1\r\nHost: {self.authority}\r\n\r\n".encode())
        self.stream.flush()
        status = self.stream.readline(1024)
        for _ in range(30):
            line = self.stream.readline(1024)
            if line in (b"\r\n", b""):
                break
        else:
            raise AssertionError("unbounded CONNECT response")
        return status

    def send(self, word):
        self.stream.write((word + "\n").encode())
        self.stream.flush()
        return self.stream.readline(1024)

    def close(self):
        self.stream.close()
        self.socket.close()


def kept(stack, port, host, target):
    flow = Flow(port, host, target)
    stack.callback(flow.close)
    assert b" 200 " in flow.open()
    return flow


def stop(process):
    if process.poll() is None:
        process.send_signal(signal.SIGINT)
        process.wait(timeout=10)


def check_exit(flow, token, expected):
    actual = flow.send(token)
    assert actual == f"{expected}:{token}\n".encode(), (token, actual, expected)
    print(f"{token}: {expected}", flush=True)


def scenario(cli_path, engine_path):
    assert {name for _, name in socket.if_nameindex()} == {"lo"}, "require loopback-only namespace"
    # A mistaken DIRECT path for the selected domain can reach the very real
    # direct origin below in this isolated environment, and is therefore observable.
    assert any(r[4][0] == LOOP for r in socket.getaddrinfo(SELECTOR_HOST, 0, socket.AF_INET))
    with tempfile.TemporaryDirectory(prefix="slyne-live-node-test-") as root, contextlib.ExitStack() as cleanup:
        root = Path(root)
        env = {key: os.environ[key] for key in ("PATH", "LD_LIBRARY_PATH", "LANG", "LC_ALL") if key in os.environ}
        home = root / "home"
        home.mkdir()
        env.update(HOME=str(home), XDG_CONFIG_HOME=str(home), TMPDIR=str(root), NO_PROXY=LOOP)
        direct = serving(cleanup, Direct, "D")
        target = direct.server_address[1]
        gateway_a = serving(cleanup, Socks, "A", target)
        gateway_b = serving(cleanup, Socks, "B", target)
        port = local_port()
        config = root / "relay.toml"
        config.write_text(f"port = {port}\ncore = {json.dumps(str(engine_path))}\n")
        cli = [str(cli_path), "--config", str(config)]

        def action(op, body=None, error=None):
            r = subprocess.run([*cli, "desktop", op], capture_output=True, text=True, env=env,
                               input=json.dumps(body) if body is not None else None, timeout=7)
            assert not r.stderr, r.stderr
            reply = json.loads(r.stdout)
            assert bool(reply["ok"]) == (error is None) == (r.returncode == 0), (op, reply)
            if error is not None:
                assert reply["error"] == error, (op, reply)
            for forbidden in ["bearer", "certificate", "fingerprint", "Node-00"]:
                assert forbidden not in r.stdout, (op, "private runtime details escaped")
            return reply

        def import_source(id_, sock_port):
            file = root / (id_ + ".yaml")
            file.write_text("proxies:\n"
                f"  - {{name: Central, type: socks5, server: {LOOP}, port: {sock_port}, udp: false}}\n")
            reply = action("source-import", {"source_id": id_, "label": f"Fixture {id_}", "source": str(file)})
            source, = [row for row in reply["sources"] if row["id"] == id_]
            node, = source["nodes"]
            assert node["label"] == "Central"
            return {"source_id": id_, "node_id": node["id"]}

        action("browser-profile-save", {
            "id": "live-fixture", "if_revision": None,
            "rules": [{"kind": "exact", "domain": SELECTOR_HOST, "route": "proxy"}],
        })
        a = import_source("aaa", gateway_a.server_address[1])
        b = import_source("bbb", gateway_b.server_address[1])
        assert a["node_id"] != b["node_id"]
        action("node-select", a)
        assert action("node-status")["state"] == "not_enabled"

        def launch():
            logfile = root / "relay.log"
            log = cleanup.enter_context(logfile.open("w"))
            process = subprocess.Popen([*cli, "run", "--browser-profile", "live-fixture", "--live-nodes"], env=env, stdout=log, stderr=log)
            cleanup.callback(stop, process)
            for _ in range(80):
                if process.poll() is not None:
                    raise AssertionError(logfile.read_text()[-1500:])
                v = action("node-status")
                if v["state"] == "active":
                    return process, v
                time.sleep(.08)
            raise AssertionError("no proven live selector: " + logfile.read_text()[-1500:])

        process, first = launch()
        eid = first["session_id"]
        assert first["current"] == a and first["loaded"] == [a, b], first
        assert action("diagnostics")["state"] == "not_enabled", "switching must not turn on traffic logging"
        keep_a = kept(cleanup, port, SELECTOR_HOST, target)
        keep_direct = kept(cleanup, port, LOOP, target)
        check_exit(keep_a, "existing-development-connection", "A")
        check_exit(keep_direct, "existing-direct-connection", "D")

        def apply(target, before, session=eid, error=None):
            return action("node-apply", {"if_session": session, "if_current": before, "target": target}, error=error)

        missing = {"source_id": b["source_id"], "node_id": "not-a-loaded-id"}
        apply(missing, a, error="node_not_loaded_in_running_session")
        crossed = {"source_id": a["source_id"], "node_id": b["node_id"]}
        apply(crossed, a, error="node_not_loaded_in_running_session")
        assert action("node-status")["current"] == a
        saved_b = action("node-select", b)
        assert saved_b["applied_live"] is False
        assert action("node-status")["current"] == a, "saving must not silently switch traffic"
        receipt = apply(b, a)
        assert receipt["changed"] and receipt["applied_live"] and not receipt["persisted"]
        assert receipt["current"] == b and receipt["session_id"] == eid
        assert action("node-status")["current"] == b
        assert apply(b, b)["changed"] is False
        keep_b = kept(cleanup, port, SELECTOR_HOST, target)
        check_exit(keep_b, "new-development-connection", "B")
        check_exit(keep_a, "old-development-connection-stays", "A")
        check_exit(keep_direct, "direct-connection-stays", "D")
        check_exit(kept(cleanup, port, LOOP, target), "new-unmatched-remains-direct", "D")

        apply(a, a, error="live_node_selection_changed")
        assert action("node-status")["current"] == b
        gateway_b.reject.set()
        prior = direct.count(), gateway_a.count()
        failed = Flow(port, SELECTOR_HOST, target)
        try:
            status = failed.open()
            if b" 200 " in status:
                assert failed.send("must-not-direct-or-use-a") == b""
        except ConnectionResetError:
            pass
        finally:
            failed.close()
        assert gateway_b.rejected.wait(3), "must observe rejection at the exact selected upstream"
        time.sleep(.2)
        assert (direct.count(), gateway_a.count()) == prior, "fallback dialed an unintended exit"
        assert action("node-status")["current"] == b, "unhealthy is not permission to switch"
        check_exit(keep_b, "old-b-remains-even-while-new-b-is-refused", "B")

        # A changed source doesn't grant permission to an unbound replacement.
        new_b = import_source("bbb", gateway_a.server_address[1])
        assert new_b["node_id"] != b["node_id"]
        assert action("node-status")["current_still_configured"] is False
        apply(b, b, error="live_node_target_no_longer_configured")
        apply(new_b, b, error="node_not_loaded_in_running_session")
        assert action("node-status")["current"] == b
        receipt = apply(a, b)
        assert receipt["current"] == a
        check_exit(kept(cleanup, port, SELECTOR_HOST, target), "explicit-return-routes-new-flows", "A")
        check_exit(keep_b, "existing-b-still-not-reclassified", "B")
        saved = action("sources")["selection"]
        assert saved["node_id"] == b["node_id"] and saved["state"] == "missing"
        action("node-select", a)
        stop(process)
        assert action("node-status")["state"] == "stopped"
        apply(a, a, error="live_node_session_stopped")
        current_process, second = launch()
        assert second["current"] == a and second["session_id"] != eid
        apply(a, a, error="live_node_session_changed")
        stop(current_process)
        assert not any(s.bad.is_set() for s in [direct, gateway_a, gateway_b])
        print("passed: exact duplicate labels, held/new TCP, guarded rejection, stale source, restart CAS", flush=True)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("relay", type=lambda name: Path(name).resolve(strict=True))
    p.add_argument("engine", type=lambda name: Path(name).resolve(strict=True))
    a = p.parse_args()
    if not __debug__ or not hasattr(socket, "if_nameindex"):
        p.error("run with assertions enabled in an isolated Linux namespace")
    scenario(a.relay, a.engine)


if __name__ == "__main__":
    main()
