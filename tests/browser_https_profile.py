"""Real Chromium and Mihomo, using only explicit loopback TLS and SOCKS fixtures.

Run in an isolated loopback-only network namespace. No system proxy, CA store,
installed browser profile, provider, or remote service is used.
"""
import argparse
import base64
import contextlib
from dataclasses import dataclass
import hashlib
import http.server
import json
import os
from pathlib import Path
import re
import select
import signal
import socket
import socketserver
import ssl
import sys
import subprocess
import tempfile
import threading
import time

LOOP = "127.0.0.1"
DIRECT = "direct.example.test"
DEFAULT = "unlisted.test"
PROXIED = "proxy.example.test"
UNTRUSTED = "untrusted.example.test"
REFUSED = "refused.example.test"
OFFLINE = "offline.example.test"
NAMES = {DIRECT, DEFAULT, PROXIED, UNTRUSTED, REFUSED, OFFLINE}
GATEWAY_NAMES = {PROXIED, UNTRUSTED, REFUSED, OFFLINE}


@dataclass(frozen=True)
class Observation:
    phase: str
    host: str
    peer: int | None = None
    path: str | None = None


class Record:
    def __init__(self):
        self.lock = threading.Lock()
        self.rows = []

    def note(self, phase, host, peer=None, path=None):
        with self.lock:
            self.rows.append(Observation(phase, host, peer, path))

    def get(self, *, phase=None, host=None, path=None):
        with self.lock:
            return tuple(r for r in self.rows if (phase is None or r.phase == phase)
                         and (host is None or r.host == host) and (path is None or r.path == path))

    def expect(self, **query):
        deadline = time.monotonic() + 3
        while time.monotonic() < deadline:
            result = self.get(**query)
            if result:
                return result
            time.sleep(0.02)
        raise AssertionError((query, self.get()))

    def no_new_origin(self, host):
        # Catch a direct TLS attempt, not just a successful leaked HTTP request.
        # Wait through ordinary asynchronous retry/reordering within the fixture.
        time.sleep(0.35)
        assert not self.get(phase="sni", host=host), self.get(host=host)
        assert not self.get(phase="https", host=host), self.get(host=host)


def make_cert(root, name, hosts, openssl, env):
    key, cert = (root / (name + suffix) for suffix in (".key", ".crt"))
    pins = "subjectAltName=" + ",".join("DNS:" + host for host in sorted(hosts))

    def ossl(*args, data=None):
        return subprocess.run([openssl, *args], input=data, check=True, timeout=15,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env).stdout

    ossl("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1",
         "-nodes", "-days", "1", "-subj", "/CN=" + sorted(hosts)[0], "-addext", pins,
         "-keyout", str(key), "-out", str(cert))
    public = ossl("x509", "-pubkey", "-noout", "-in", str(cert))
    der = ossl("pkey", "-pubin", "-outform", "DER", data=public)
    pin = base64.b64encode(hashlib.sha256(der).digest()).decode("ascii")
    server = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    server.minimum_version = ssl.TLSVersion.TLSv1_2
    server.set_alpn_protocols(["http/1.1"])
    server.load_cert_chain(cert, key)
    return server, pin


class OriginHandler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def do_GET(self):
        name = self.connection.fixture_sni
        host, _, port = self.headers["Host"].partition(":")
        if host != name or port != str(self.server.server_address[1]):
            self.send_error(421)
            return
        self.server.evidence.note("https", host, self.client_address[1], self.path)
        self.close_connection = True
        body = (self.server.marker + " " + name + " " + self.path).encode()
        self.send_response(200)
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Type", "text/plain")
        self.send_header("Connection", "close")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


class Origin(http.server.ThreadingHTTPServer):
    def __init__(self, evidence, contexts, marker):
        super().__init__((LOOP, 0), OriginHandler)
        self.evidence = evidence
        self.marker = marker
        self.context = contexts[DIRECT]

        def name_check(conn, name, _):
            if name not in contexts:
                return ssl.ALERT_DESCRIPTION_UNRECOGNIZED_NAME
            conn.fixture_sni = name
            conn.context = contexts[name]
            evidence.note("sni", name, conn.getpeername()[1])
            return None

        self.context.set_servername_callback(name_check)

    def process_request_thread(self, request, address):
        try:
            request.settimeout(5)
            with self.context.wrap_socket(request, server_side=True) as tls:
                self.finish_request(tls, address)
        except (ssl.SSLError, TimeoutError, ConnectionError):
            pass  # Includes intentional bad-certificate/cancelled speculative connections.
        finally:
            request.close()


def read_exact(conn, size):
    result = bytearray()
    while len(result) < size:
        fragment = conn.recv(size - len(result))
        if not fragment:
            raise ConnectionError("incomplete fixture SOCKS message")
        result.extend(fragment)
    return bytes(result)


class SocksRelay(socketserver.BaseRequestHandler):
    """One allowlisted local destination. No TLS context, cert, or HTTP synthesis."""

    def handle(self):
        conn = self.request
        conn.settimeout(6)
        try:
            self.exchange(conn)
        except (ConnectionError, TimeoutError):
            pass

    def exchange(self, conn):
        version, count = read_exact(conn, 2)
        assert version == 5 and 0 in read_exact(conn, count)
        conn.sendall(b"\x05\x00")
        assert read_exact(conn, 4) == b"\x05\x01\x00\x03", "expected SOCKS hostname CONNECT"
        host = read_exact(conn, read_exact(conn, 1)[0]).decode("ascii")
        port = int.from_bytes(read_exact(conn, 2), "big")
        if host not in GATEWAY_NAMES or port != self.server.origin_port:
            self.server.evidence.note("wrong_target", host)
            conn.sendall(b"\x05\x02\x00\x01\x7f\x00\x00\x01\x00\x00")
            return
        if host == REFUSED:
            self.server.evidence.note("socks_refused", host)
            conn.sendall(b"\x05\x05\x00\x01\x7f\x00\x00\x01\x00\x00")
            return

        # The only destination is the fixture's IPv4 listener, not DNS or the requested path.
        with socket.create_connection((LOOP, self.server.origin_port), timeout=5) as upstream:
            peer = upstream.getsockname()[1]
            conn.sendall(b"\x05\x00\x00\x01\x7f\x00\x00\x01\x00\x00")
            record_header = read_exact(conn, 5)
            assert record_header[:2] == b"\x16\x03", "expected raw TLS ClientHello record"
            self.server.evidence.note("socks_tls", host, peer)
            upstream.sendall(record_header)
            while True:
                readable, _, _ = select.select([conn, upstream], [], [], 6)
                if not readable:
                    return
                for src in readable:
                    data = src.recv(16_384)
                    if not data:
                        return
                    (upstream if src is conn else conn).sendall(data)


class Gateway(socketserver.ThreadingTCPServer):
    daemon_threads = True

    def __init__(self, evidence, origin_port):
        super().__init__((LOOP, 0), SocksRelay)
        self.evidence = evidence
        self.origin_port = origin_port

    def handle_error(self, _, address):
        self.evidence.note("socks_fixture_error", LOOP, address[1])
        super().handle_error(_, address)


def started(stack, server):
    stack.enter_context(server)
    worker = threading.Thread(target=server.serve_forever, daemon=True, kwargs={"poll_interval": .05})
    worker.start()
    stack.callback(server.shutdown)
    return server.server_address[1]


def free_port():
    with socket.socket() as sock:
        sock.bind((LOOP, 0))
        return sock.getsockname()[1]


def wait_ready(process, port, logfile):
    for _ in range(140):
        if process.poll() is not None:
            raise RuntimeError("relay exited: " + logfile.read_text()[-1400:])
        try:
            with socket.create_connection((LOOP, port), timeout=.15):
                return
        except OSError:
            time.sleep(.05)
    raise AssertionError("proxy listener not ready: " + logfile.read_text()[-1400:])


def stop_relay(process):
    if process.poll() is None:
        # Graceful Relay termination owns cleanup of its launched Mihomo child.
        process.send_signal(signal.SIGINT)
        process.wait(timeout=10)


def child_env(root):
    keep = ("PATH", "LD_LIBRARY_PATH", "LANG", "LC_ALL")
    env = {k: os.environ[k] for k in keep if k in os.environ}
    home = root / "home"
    home.mkdir()
    env.update(HOME=str(home), XDG_CONFIG_HOME=str(home), XDG_CACHE_HOME=str(home),
               TMPDIR=str(root), NO_PROXY="127.0.0.1")
    return env


def make_policy(cfg, port, engine, gateway_port):
    cfg.write_text(f'''
port = {port}
core = {json.dumps(str(engine))}
[[manual]]
name = "test-only loopback"
type = "socks5"
server = "{LOOP}"
port = {gateway_port}
udp = false
''', encoding="utf-8")


def call(cli, *args, env, body=None):
    return subprocess.run([*cli, *args], text=True, check=True, timeout=10, env=env,
                          input=None if body is None else json.dumps(body),
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE).stdout


class Cdp:
    """Minimal owner-only pipe to a fresh Chromium, no debug socket or external package."""

    def __init__(self, process):
        self.process = process
        self._input = bytearray()
        self.events = []
        self.next_id = 0
        self.target = None

    def _read(self, deadline):
        while 0 not in self._input:
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not select.select([self.process.stdout], [], [], remaining)[0]:
                raise AssertionError("Chromium CDP pipe timed out")
            chunk = os.read(self.process.stdout.fileno(), 8192)
            assert chunk, f"Chromium closed its CDP pipe ({self.process.poll()})"
            self._input.extend(chunk)
            assert len(self._input) <= 2 * 1024 * 1024, "fixture CDP message exceeds limit"
        end = self._input.index(0)
        raw = bytes(self._input[:end])
        del self._input[:end + 1]
        return json.loads(raw)

    def call(self, method, params=None, browser=False):
        self.next_id += 1
        head = {"id": self.next_id, "method": method, "params": params or {}}
        if self.target and not browser:
            head["sessionId"] = self.target
        self.process.stdin.write(json.dumps(head).encode() + b"\0")
        self.process.stdin.flush()
        deadline = time.monotonic() + 9
        while True:
            message = self._read(deadline)
            if message.get("id") == self.next_id:
                assert "error" not in message, (method, message)
                return message["result"]
            self.events.append(message)
            assert len(self.events) < 2000, "too many fixture CDP events"

    def open(self):
        product = self.call("Browser.getVersion")["product"]
        target = self.call("Target.createTarget", {"url": "about:blank"})["targetId"]
        self.target = self.call("Target.attachToTarget", {"targetId": target, "flatten": True})["sessionId"]
        self.call("Network.enable")
        self.call("Page.enable")
        print(f"Browser: {product}", flush=True)

    def navigate(self, url):
        self.events.clear()
        loaded = self.call("Page.navigate", {"url": url})
        if "errorText" in loaded:
            return {"error": loaded["errorText"]}
        deadline = time.monotonic() + 7
        while time.monotonic() < deadline:
            value = self.call("Runtime.evaluate", {
                "expression": "({url:document.URL, ready:document.readyState, body:document.body?.innerText})",
                "returnByValue": True,
            }).get("result", {}).get("value", {})
            events = [e.get("params", {}) for e in self.events if e.get("method") == "Network.responseReceived"]
            matches = [e["response"] for e in events if e["type"] == "Document" and e["response"]["url"] == url]
            if matches and value.get("url") == url and value.get("ready") in ("interactive", "complete"):
                assert len(matches) == 1, matches
                return {"response": matches[0], "body": value.get("body")}
            time.sleep(.03)
        raise AssertionError("Chromium did not reach a verified HTTPS document: " + url)


@contextlib.contextmanager
def open_browser(args, root, env, pac_url, pin):
    flags = [
        "--headless", "--remote-debugging-pipe", f"--user-data-dir={root / 'chromium-profile'}",
        "--disable-background-networking", "--disable-component-update", "--disable-sync",
        "--disable-quic", "--disable-dev-shm-usage", "--no-first-run", "--no-default-browser-check",
        "--disable-features=DnsOverHttps,NetworkPrediction",
        f"--host-resolver-rules=MAP *.test {LOOP}, EXCLUDE {LOOP}, MAP * ~NOTFOUND",
        f"--proxy-pac-url={pac_url}", f"--ignore-certificate-errors-spki-list={pin}",
    ]
    if args.linux_nested_sandbox:
        flags.append("--no-sandbox")  # This script refuses to start outside an isolated loopback netns.
    with (root / "chrome.log").open("wb") as log:
        # Chromium uses fd 3 and 4 for the private pipes; preserve them across exec.
        argv = ["/bin/sh", "-c", 'exec "$@" 3<&0 4>&1 </dev/null >/dev/null',
                "fixture-browser", str(args.chromium), *flags, "about:blank"]
        proc = subprocess.Popen(argv, env=env, stdout=subprocess.PIPE, stdin=subprocess.PIPE,
                                stderr=log, start_new_session=True)
        cdp = Cdp(proc)
        try:
            cdp.open()
            yield cdp
        except Exception:
            log.flush()
            print((root / "chrome.log").read_text(errors="replace")[-1600:])
            raise
        finally:
            if proc.poll() is None:
                # Closing both control pipes first shuts down the Chromium owned by this fixture.
                proc.stdin.close()
                proc.stdout.close()
                try:
                    proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    os.killpg(proc.pid, signal.SIGTERM)
                    try:
                        proc.wait(timeout=3)
                    except subprocess.TimeoutExpired:
                        os.killpg(proc.pid, signal.SIGKILL)
                        proc.wait(timeout=3)


def capture_gui_handoff(args, root, env, cfg, cli, saved):
    """Actual X11 pointer and clipboard on the packaged-layout GUI/CLI pair."""
    from desktop_managed_listener import native_session

    selected = saved["profile"]
    profile, rev = selected["id"], selected["revision"]
    env = {**env, "LANGUAGE": "en_US", "LANG": "C.UTF-8"}
    page = [{"t": .35, "key": "nav-rules"}, {"t": .8, "key": "rules-domains"}]
    def desktop(op, *options, body=None, ok=True):
        r = subprocess.run([*cli, "desktop", op, *options], env=env, text=True,
            timeout=25, capture_output=True, input=json.dumps(body) if body is not None else None)
        value = json.loads(r.stdout)
        assert (r.returncode == 0) == ok and value["ok"] == ok and not r.stderr, (op, value.get("error"))
        return value
    def state():
        return desktop("listener-status")["local_listener"]
    def scene(name, extra, seconds):
        steps, tree = (root / (name + x) for x in (".steps.json", ".tree.json"))
        steps.write_text(json.dumps(page + extra))
        subprocess.run([args.gui, "--config", cfg, "--ui-test-companion", "--realtime",
            "--script", steps, "--tree", tree, "--at", str(seconds),
            "--theme", "light", "--scale", "1", "--prefer", "reduce-motion"],
            env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=seconds+15, check=True)
        result = json.loads(tree.read_text())
        assert "data:application/x-ns-proxy-autoconfig" not in tree.read_text()
        return result
    def center(s, key):
        e = next(x for x in s["elements"] if x.get("key") == key and not x.get("inert"))
        x,y,w,h = e["rect"]
        return (round(x+w/2), round(y+h/2))
    def stop():
        l = state()
        if l["running"] and l.get("browser_profile") == profile:
            desktop("listener-stop", "--if-session", l["session"])
    idle = scene("before-start", [], 2.25)
    assert not any(x.get("key") == "browser-copy-handoff" for x in idle["elements"])
    active_layout = scene("measure-copy-position", [{"t": 1.45, "key": "browser-start-proxy"}], 3.8)
    assert state()["browser_revision"] == rev
    stop()
    assert not state()["running"]
    captured = {}

    def visit(click, write, capture, wait, clipboard):
        click(*center(idle, "nav-rules")); time.sleep(.2)
        click(*center(idle, "rules-domains")); time.sleep(.65)
        click(*center(idle, "browser-start-proxy"))
        wait(lambda: state()["running"])
        l = state()
        assert l["browser_profile"] == profile and l["browser_revision"] == rev
        assert l["scope"] == "managed_loopback" and not l["app_capture"] and not l["tun"]
        request = {"id": profile, "if_revision": rev, "if_session": l["session"]}
        wrong_session = desktop("browser-profile-handoff", body={**request, "if_session": "0"*32}, ok=False)
        assert wrong_session["error"] == "listener_session_changed" and "handoff" not in wrong_session
        wrong_rev = desktop("browser-profile-handoff", body={**request, "if_revision": "0"*64}, ok=False)
        assert wrong_rev["error"] == "browser_profile_changed" and "handoff" not in wrong_rev
        expected = desktop("browser-profile-handoff", body=request)["handoff"]
        assert expected["kind"] == "inline_pac_url" and expected["revision"] == rev
        assert expected["listener_session"] == l["session"]
        time.sleep(.55)
        click(*center(active_layout, "browser-copy-handoff"))
        data_url = wait(clipboard)
        assert data_url == expected["config_url"], "native clipboard is not the matching CLI artifact"
        assert state()["session"] == l["session"]
        capture("native-browser-config-copied")
        # Keep the running revision, but change the actual saved policy externally.
        changed = desktop("browser-profile-save", body={
            "id": profile, "if_revision": rev, "rules": [{"kind": "exact", "domain": PROXIED, "route": "direct"}]
        })["profile"]["revision"]
        assert changed != rev and state()["browser_revision"] == rev
        for desired in (rev, changed):
            failed = desktop("browser-profile-handoff", body={**request, "if_revision": desired}, ok=False)
            assert failed["error"] == "browser_profile_changed" and "handoff" not in failed
        # The still-open GUI has not refreshed, so enforce a real stale click.
        click(*center(active_layout, "browser-copy-handoff")); time.sleep(.65)
        assert clipboard() == data_url
        capture("native-browser-config-stale-refused")
        restored = desktop("browser-profile-save", body={
            "id": profile, "if_revision": changed, "rules": selected["rules"]
        })["profile"]["revision"]
        assert restored == rev and state()["session"] == l["session"]
        captured.update(data=data_url, request=request, profile=profile, revision=rev)
    native_session(args, root / "x11-browser-handoff", env, args.gui, cfg, None, None, None, None,
                  visit=visit, clipboard=True)
    assert captured and state()["running"]
    return captured, stop, desktop


def scenario(args):
    evidence = Record()
    with tempfile.TemporaryDirectory(prefix="slyne-chromium-tls-") as tmp, contextlib.ExitStack() as stack:
        root = Path(tmp)
        env = child_env(root)
        trusted = NAMES - {UNTRUSTED}
        tls, pin = make_cert(root, "trusted", trusted, args.openssl, env)
        wrong_tls, wrong_pin = make_cert(root, "unknown", {UNTRUSTED}, args.openssl, env)
        assert pin != wrong_pin
        contexts = {host: tls for host in trusted}
        contexts[UNTRUSTED] = wrong_tls
        marker = "fixture-" + os.urandom(12).hex()
        origin_port = started(stack, Origin(evidence, contexts, marker))
        gateway_port = started(stack, Gateway(evidence, origin_port))
        listen = free_port()
        cfg = root / "relay.toml"
        make_policy(cfg, listen, args.engine, gateway_port)
        cli = [str(args.relay), "--config", str(cfg)]

        # Use the real desktop save operation (same as the Rules form), not a handwritten PAC.
        saved = json.loads(call(cli, "desktop", "browser-profile-save", env=env, body={
            "id": "tls-fixture", "if_revision": None,
            "rules": [{"kind": "suffix", "domain": "example.test", "route": "proxy"},
                      {"kind": "exact", "domain": DIRECT, "route": "direct"}],
        }))
        assert saved["ok"] and saved["applied_live"] is False
        captured = None
        prefix = "data:application/x-ns-proxy-autoconfig;base64,"
        if args.gui:
            # Always clean up even if a staged native action fails before handing off.
            def cleanup_listener():
                l = json.loads(call(cli, "desktop", "listener-status", env=env))["local_listener"]
                if l.get("browser_profile") == "tls-fixture" and l["running"]:
                    call(cli, "desktop", "listener-stop", "--if-session", l["session"], env=env)
            stack.callback(cleanup_listener)
            captured, stop, desktop = capture_gui_handoff(args, root, env, cfg, cli, saved)
            pac_url = captured["data"]
            assert pac_url.startswith(prefix)
            pac = base64.b64decode(pac_url[len(prefix):], validate=True)
            # The browser receives the clipboard payload, not this independently generated cross-check.
            assert pac == call(cli, "browser", "pac", "tls-fixture", env=env).encode("utf-8")
        else:
            pac = call(cli, "browser", "pac", "tls-fixture", env=env).encode("utf-8")
            pac_url = prefix + base64.b64encode(pac).decode("ascii")
            path = root / "relay.log"
            log = stack.enter_context(path.open("w+", encoding="utf-8"))
            process = subprocess.Popen([*cli, "run", "--browser-profile", "tls-fixture"],
                                       env=env, stdout=log, stderr=log)
            def stop():
                stop_relay(process)
            stack.callback(stop)
            wait_ready(process, listen, path)
        assert b"; DIRECT" not in pac, "a selected PAC route must not include direct fallback"

        with open_browser(args, root, env, pac_url, pin) as chrome:
            def navigate(host, path):
                return chrome.navigate(f"https://{host}:{origin_port}{path}")

            def proven(host, path, proxied):
                result = navigate(host, path)
                assert "error" not in result, (host, result)
                assert result["response"]["status"] == 200, result
                assert result["body"] == f"{marker} {host} {path}"
                tls_details = result["response"].get("securityDetails")
                assert tls_details and tls_details["protocol"] in ("TLS 1.3", "TLS 1.2"), tls_details
                observed, = evidence.expect(phase="https", host=host, path=path)
                assert any(row.peer == observed.peer for row in evidence.expect(phase="sni", host=host))
                if proxied:
                    assert any(row.peer == observed.peer for row in evidence.expect(phase="socks_tls", host=host))
                else:
                    assert not evidence.get(phase="socks_tls", host=host)
                    assert not evidence.get(phase="wrong_target", host=host)
                    assert observed.peer not in [row.peer for row in evidence.get(phase="socks_tls")]
                print(f"{host} {'via SOCKS tunnel' if proxied else 'direct'} ({tls_details['protocol']})", flush=True)

            def rejected(host, path, expected_errors):
                result = navigate(host, path)
                match = re.search(r"net::([A-Z0-9_]+)", result.get("error", ""))
                assert match and match.group(1) in expected_errors, (host, result)
                print(f"{host} refused: {match.group(1)}", flush=True)

            proven(DIRECT, "/exact-direct", False)
            proven(PROXIED, "/suffix-proxy", True)
            proven(DEFAULT, "/default-direct", False)

            rejected(UNTRUSTED, "/must-not-trust", {"ERR_CERT_AUTHORITY_INVALID"})
            bad_tunnel = evidence.expect(phase="socks_tls", host=UNTRUSTED)
            bad_sni = evidence.expect(phase="sni", host=UNTRUSTED)
            assert {x.peer for x in bad_tunnel} & {x.peer for x in bad_sni}
            assert not evidence.get(phase="https", host=UNTRUSTED), evidence.get(host=UNTRUSTED)

            rejected(REFUSED, "/must-not-fallback", {
                "ERR_TUNNEL_CONNECTION_FAILED", "ERR_CONNECTION_CLOSED", "ERR_CONNECTION_RESET",
            })
            evidence.expect(phase="socks_refused", host=REFUSED)
            evidence.no_new_origin(REFUSED)
            proven(DIRECT, "/unchanged-after-refusal", False)

            stop()
            if captured is not None:
                stopped_reply = desktop("browser-profile-handoff", body=captured["request"], ok=False)
                assert stopped_reply["error"] == "browser_listener_not_verified" and "handoff" not in stopped_reply
            try:
                with socket.create_connection((LOOP, listen), timeout=.5):
                    raise AssertionError("Relay/Mihomo still listening after Stop")
            except ConnectionRefusedError:
                pass
            rejected(OFFLINE, "/must-not-fallback", {
                "ERR_PROXY_CONNECTION_FAILED", "ERR_CONNECTION_REFUSED",
            })
            evidence.no_new_origin(OFFLINE)
            proven(DEFAULT, "/unchanged-with-proxy-off", False)
            assert not evidence.get(phase="wrong_target")
            assert not evidence.get(phase="socks_fixture_error")
        assert cfg.is_file()
        if captured is not None and args.proof:
            args.proof.mkdir(parents=True,exist_ok=True)
            digest = hashlib.sha256(pac.encode() if isinstance(pac, str) else pac).hexdigest()
            report = {
                "profile": captured["profile"], "revision": captured["revision"], "pac_sha256": digest,
                "native_x11_clipboard": True, "clipboard_matches_attested_cli": True,
                "tls_sni_same_ipv4_and_port": True, "exact_direct": DIRECT, "suffix_proxy": PROXIED,
                "default_direct": DEFAULT, "untrusted_certificate_rejected": True,
                "refused_and_stopped_listener_no_origin_sni": True, "direct_still_works": True,
                "stale_revision_and_session_no_config": True, "existing_browser_or_system_settings_changed": False,
                "browser": subprocess.check_output([args.chromium, "--version"],text=True,env=env).strip(),
            }
            (args.proof/"browser-handoff-https.json").write_text(json.dumps(report,indent=2)+"\n")
        print("PASS: actual Chromium HTTPS split and fail-closed proxy route with old config after listener stop",flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("relay", "engine", "chromium", "openssl"):
        parser.add_argument("--" + arg, type=lambda p: Path(p).resolve(strict=True), required=True)
    for arg in ("gui", "xvfb"):
        parser.add_argument("--" + arg, type=lambda p: Path(p).resolve(strict=True))
    parser.add_argument("--proof", type=Path)
    parser.add_argument("--linux-nested-sandbox", action="store_true",
                        help="allow Chromium's per-process no-sandbox test mode only when Linux already has a loopback-only namespace")
    args = parser.parse_args()
    if bool(args.gui) != bool(args.xvfb):
        parser.error("--gui and --xvfb are used together for a real clipboard handoff")
    if args.gui and args.gui.parent != args.relay.parent:
        parser.error("the desktop and CLI must be adjacent as in the installed layout")
    if not sys.platform.startswith("linux"):
        parser.error("run this fixture in a Linux loopback-only network namespace")
    # /proc is namespaced with this test's network stack. Some executors
    # restrict netlink's interface enumeration even in an unshared namespace.
    interfaces = {line.split(":")[0].strip() for line in Path("/proc/net/dev").read_text().splitlines()[2:]}
    if interfaces != {"lo"}:
        parser.error("refusing non-isolated network: run the fixture with only interface lo")
    if not __debug__:
        parser.error("test assertions must stay enabled")
    scenario(args)


if __name__ == "__main__":
    main()
