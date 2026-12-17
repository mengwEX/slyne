"""Real Chrome + Relay/Mihomo. All requests and fixtures are loopback-only."""
import argparse
import contextlib
import http.server
import json
import os
from pathlib import Path
import queue
import shutil
import signal
import socket
import socketserver
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.request

LOOP = "127.0.0.1"
DIRECT_HOSTS = {"direct-only.test", "default-direct.test", "notexample.test",
                "child.exact-only.test", "direct.example.test"}
PROXY_HOSTS = {"proxy-only.test", "child.example.test", "exact-only.test"}
direct, proxied = queue.Queue(), queue.Queue()
PAC = b""
NET = urllib.request.build_opener(urllib.request.ProxyHandler({}))


class Origin(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_): pass

    def do_GET(self):
        host = self.headers["Host"].split(":", 1)[0]
        if self.path == "/relay.pac" and host == LOOP:
            body, media = PAC, "application/x-ns-proxy-autoconfig"
        else:
            direct.put((host, self.path))
            body, media = b"<p>ORIGIN_DIRECT</p>", "text/html"
        self.send_response(200)
        self.send_header("Content-Type", media)
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


class SocksFixture(socketserver.StreamRequestHandler):
    def handle(self):
        self.connection.settimeout(5)
        version, count = self.rfile.read(2)
        assert version == 5 and 0 in self.rfile.read(count)
        self.wfile.write(b"\x05\x00")
        version, action, reserved, address_type = self.rfile.read(4)
        assert (version, action, reserved, address_type) == (5, 1, 0, 3)
        hostname = self.rfile.read(self.rfile.read(1)[0]).decode("ascii")
        port = int.from_bytes(self.rfile.read(2), "big")
        assert hostname in PROXY_HOSTS and port == ORIGIN_PORT, (hostname, port)
        self.wfile.write(b"\x05\x00\x00\x01\x7f\x00\x00\x01\x00\x00")
        _, path, _ = self.rfile.readline(4096).decode().strip().split()
        while self.rfile.readline(4096).strip(): pass
        proxied.put((hostname, path))
        body = b"<p>FIXTURE_PROXY</p>"
        self.wfile.write(b"HTTP/1.1 200 OK\r\nConnection: close\r\nCache-Control: no-store\r\n"
                         b"Content-Type: text/html\r\nContent-Length: %d\r\n\r\n" % len(body) + body)


class ThreadedTCP(socketserver.ThreadingTCPServer):
    daemon_threads = True


def wait_port(port, process):
    stop = time.monotonic() + 15
    while time.monotonic() < stop:
        if process.poll() is not None:
            raise RuntimeError(f"fixture process exited with {process.returncode}")
        try:
            with socket.create_connection((LOOP, port), timeout=0.2): return
        except OSError:
            time.sleep(0.05)
    raise RuntimeError(f"fixture port {port} not ready")


def free_port():
    with socket.socket() as sock:
        sock.bind((LOOP, 0))
        return sock.getsockname()[1]


def serve(server):
    t = threading.Thread(target=server.serve_forever, daemon=True)
    t.start()
    return server.server_address[1]


def request(port, path, payload=None, method=None):
    data = None if payload is None else json.dumps(payload).encode()
    req = urllib.request.Request(f"http://{LOOP}:{port}{path}", data=data,
                                 headers={"Content-Type": "application/json"}, method=method)
    with NET.open(req, timeout=15) as resp:
        return json.load(resp)["value"]


def outcomes(events):
    out = []
    while True:
        try: out.append(events.get_nowait())
        except queue.Empty: return out


@contextlib.contextmanager
def browser(pac_url, origin_port, executable):
    flags = [
        "--disable-background-networking", "--disable-component-update", "--disable-sync",
        "--disable-features=DnsOverHttps", "--disable-dev-shm-usage", "--no-sandbox",
        f"--proxy-pac-url={pac_url}",
        f"--host-resolver-rules=MAP *.test {LOOP}, EXCLUDE {LOOP}, MAP * ~NOTFOUND",
    ]
    if executable:
        from playwright.sync_api import Error as BrowserNavigationError, sync_playwright
        with sync_playwright() as p:
            client = p.chromium.launch(executable_path=str(executable.resolve()), headless=True, args=flags)
            try:
                page = client.new_page()
                def load(host, path):
                    try:
                        page.goto(f"http://{host}:{origin_port}{path}", wait_until="domcontentloaded", timeout=8000)
                    except BrowserNavigationError as error:
                        if "ERR_" not in str(error): raise
                        raise urllib.error.URLError("browser navigation refused") from error
                    return page.content()
                yield load
            finally:
                client.close()
        return
    chrome = shutil.which("google-chrome") or shutil.which("chromium")
    driver = shutil.which("chromedriver")
    if not driver and os.environ.get("CHROMEWEBDRIVER"):
        driver = str(Path(os.environ["CHROMEWEBDRIVER"]) / "chromedriver")
    if not (chrome and driver):
        raise RuntimeError("supply Chrome + chromedriver, or --playwright-chromium with installed Playwright")
    port = free_port()
    with contextlib.ExitStack() as cleanup:
        proc = subprocess.Popen([driver, f"--port={port}"], stdout=subprocess.DEVNULL)
        def close_driver():
            if proc.poll() is None:
                proc.terminate()
                try: proc.wait(4)
                except subprocess.TimeoutExpired: proc.kill(); proc.wait()
        cleanup.callback(close_driver)
        wait_port(port, proc)
        session = request(port, "/session", {"capabilities": {"alwaysMatch": {"browserName": "chrome",
          "goog:chromeOptions": {"binary": chrome, "args": ["--headless=new", *flags]}}}})["sessionId"]
        url = f"/session/{session}"
        cleanup.callback(request, port, url, None, "DELETE")
        def load(host, path):
            request(port, url + "/url", {"url": f"http://{host}:{origin_port}{path}"})
            return request(port, url + "/source")
        yield load


def main():
    global PAC, ORIGIN_PORT
    parser = argparse.ArgumentParser()
    parser.add_argument("relay", type=Path)
    parser.add_argument("engine", type=Path)
    parser.add_argument("--playwright-chromium", type=Path)
    args = parser.parse_args()
    relay, engine = str(args.relay.resolve()), str(args.engine.resolve())
    os.environ.pop("RELAY_SUBSCRIPTION_URL", None)
    with tempfile.TemporaryDirectory() as td, contextlib.ExitStack() as cleanup:
        workspace = Path(td)
        origin = cleanup.enter_context(http.server.ThreadingHTTPServer((LOOP, 0), Origin))
        ORIGIN_PORT = serve(origin)
        cleanup.callback(origin.shutdown)
        gateway = cleanup.enter_context(ThreadedTCP((LOOP, 0), SocksFixture))
        upstream_port = serve(gateway)
        relay_port = free_port()
        config = workspace / "relay.toml"
        config.write_text(f'''
port = {relay_port}
core = {json.dumps(engine)}
[[manual]]
name = "loopback-only"
type = "socks5"
server = "{LOOP}"
port = {upstream_port}
udp = false
[browser_profiles.chrome-fixture]
rules = [
  {{kind="exact",domain="proxy-only.test",route="proxy"}},
  {{kind="exact",domain="exact-only.test",route="proxy"}},
  {{kind="exact",domain="direct-only.test",route="direct"}},
  {{kind="suffix",domain="example.test",route="proxy"}},
  {{kind="exact",domain="direct.example.test",route="direct"}},
]
''')
        cli = [relay, "--config", str(config)]
        PAC = subprocess.check_output(cli + ["browser", "pac", "chrome-fixture"])
        for hostname in sorted(DIRECT_HOSTS | PROXY_HOSTS):
            report = json.loads(subprocess.check_output(cli + ["browser", "trace", "chrome-fixture", hostname]))
            assert report["exit"] == ("selected_node" if hostname in PROXY_HOSTS else "direct"), report
            assert report["live"] is False and report["fallback"] is None
            print(json.dumps(report), flush=True)
        log = cleanup.enter_context((workspace / "relay.log").open("w+"))
        process = subprocess.Popen(cli + ["run", "--browser-profile", "chrome-fixture"], stdout=log, stderr=log)
        def stop_relay():
            if process.poll() is None:
                process.send_signal(signal.SIGINT)
                try: process.wait(8)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
            log.seek(0)
            transcript = log.read()
            assert "proxy-only.test" not in transcript and "dial TCP" not in transcript, "raw engine destinations escaped"
            assert str(workspace) not in transcript, "private config path escaped"
        cleanup.callback(stop_relay)
        wait_port(relay_port, process)
        with browser(f"http://{LOOP}:{ORIGIN_PORT}/relay.pac", ORIGIN_PORT, args.playwright_chromium) as load:
            for i, host in enumerate(sorted(PROXY_HOSTS | DIRECT_HOSTS)):
                path = f"/probe-{i}"
                token = "FIXTURE_PROXY" if host in PROXY_HOSTS else "ORIGIN_DIRECT"
                page = load(host, path)
                assert token in page, (host, token, page[:200])
                hits = set(outcomes(proxied if host in PROXY_HOSTS else direct))
                assert (host,path) in hits, (host,path,hits)
                missed = set(outcomes(direct if host in PROXY_HOSTS else proxied))
                assert (host,path) not in missed, (host,path,missed)
                print(f"observed {host} -> {token}", flush=True)
            gateway.shutdown()
            gateway.server_close()
            try: failed_page = load("proxy-only.test", "/must-not-leak")
            except urllib.error.URLError: failed_page = ""
            assert "ORIGIN_DIRECT" not in failed_page and "FIXTURE_PROXY" not in failed_page
            assert ("proxy-only.test", "/must-not-leak") not in outcomes(direct)
            assert "ORIGIN_DIRECT" in load("direct-only.test", "/still-direct")
            print("observed selected upstream refusal with no direct fallback; direct peer still works", flush=True)


if __name__ == "__main__":
    main()
