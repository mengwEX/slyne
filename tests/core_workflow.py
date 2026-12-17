"""Combined companion acceptance; one new profile, one engine, one isolated browser.
All endpoints are ephemeral loopback fixtures. No installed app, host proxy or route changes.
CI: python3 tests/core_workflow.py /path/to/relay /path/to/mihomo
Optional local runner: ... --playwright-chromium /path/to/chromium (Python Playwright installed)
"""
import argparse
import contextlib
import json
import os
from pathlib import Path
import queue
import signal
import subprocess
import tempfile
import time
import urllib.error

import browser_profile as fixture

LOOP = fixture.LOOP
unexpected = queue.Queue()


class Unselected(fixture.SocksFixture):
    def handle(self):
        unexpected.put("wrong-node")
        super().handle()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("relay", type=Path)
    ap.add_argument("engine", type=Path)
    ap.add_argument("--playwright-chromium", type=Path)
    args = ap.parse_args()
    os.environ.pop("RELAY_SUBSCRIPTION_URL", None)
    with tempfile.TemporaryDirectory() as temp, contextlib.ExitStack() as cleanup:
        root = Path(temp)
        origin = cleanup.enter_context(fixture.http.server.ThreadingHTTPServer((LOOP, 0), fixture.Origin))
        fixture.ORIGIN_PORT = fixture.serve(origin)
        cleanup.callback(origin.shutdown)
        primary = cleanup.enter_context(fixture.ThreadedTCP((LOOP, 0), fixture.SocksFixture))
        secondary = cleanup.enter_context(fixture.ThreadedTCP((LOOP, 0), Unselected))
        ports = [fixture.serve(secondary), fixture.serve(primary)]
        cleanup.callback(primary.shutdown)
        cleanup.callback(secondary.shutdown)
        port = fixture.free_port()
        config = root / "relay.toml"
        config.write_text(f"""port={port}
core={json.dumps(str(args.engine.resolve()))}
# Keep unrelated hand-written settings intact.
""")
        cli = [str(args.relay.resolve()), "--config", str(config)]
        def json_command(params, stdin=None):
            result = subprocess.run(cli + params, text=True, capture_output=True, timeout=8,
                                    input=None if stdin is None else json.dumps(stdin))
            assert result.returncode == 0 and not result.stderr, (params, result.returncode, result.stderr)
            assert str(root) not in result.stdout and "private-export-secret" not in result.stdout
            return json.loads(result.stdout)
        def desktop(action, data=None): return json_command(["desktop", action], data)
        assert desktop("browser-profiles")["profiles"] == []
        rules = [{"kind":"exact","domain":"proxy-only.test","route":"proxy"},
                 {"kind":"suffix","domain":"example.test","route":"proxy"},
                 {"kind":"exact","domain":"direct.example.test","route":"direct"}]
        first = desktop("browser-profile-save",{"id":"design","if_revision":None,"rules":rules[:1]})
        profile = desktop("browser-profile-save",{"id":"design","if_revision":first["profile"]["revision"],"rules":rules})
        assert profile["changed"] and not profile["applied_live"] and profile["scope"] == "explicit_browser_profile"
        assert desktop("browser-profiles")["profiles"] == [profile["profile"]]
        assert "# Keep unrelated hand-written settings intact." in config.read_text()
        for name, endpoint in zip(["home","work"], ports):
            path = root / (name + ".json")
            path.write_text(json.dumps({"proxies":[{"name":"Twin","type":"socks5","server":LOOP,"port":endpoint}]}))
            desktop("source-import", {"source_id":name,"label":name.title(),"source":str(path)})
        inv = desktop("sources")
        rows = {s["id"]:s for s in inv["sources"]}
        assert rows["home"]["nodes"][0]["label"] == rows["work"]["nodes"][0]["label"] == "Twin"
        assert rows["home"]["nodes"][0]["id"] != rows["work"]["nodes"][0]["id"]
        selected = {"source_id":"work","node_id":rows["work"]["nodes"][0]["id"]}
        desktop("node-select", selected)
        meta = root / "metadata.txt"
        meta.write_text("Subscription-Userinfo: upload=1024; download=2048; total=8192; expire=2000000000; other=private-export-secret")
        inv = desktop("source-allowance", {"source_id":"work","metadata_file":str(meta)})
        rows = {s["id"]:s for s in inv["sources"]}
        assert rows["work"]["allowance"]["remaining_bytes"] == 5120
        assert rows["work"]["allowance"]["expires_at_unix"] == 2000000000
        assert rows["home"]["allowance"]["state"] == "unknown"
        saved_plan = rows["work"]["allowance"].copy()
        assert desktop("update-check")["auto_install"] is False
        planned = desktop("browser-profile-trace", {"id":"design","hostname":"proxy-only.test"})
        legacy_trace = json_command(["browser","trace","design","proxy-only.test"])
        assert all(planned[k] == v for k, v in legacy_trace.items())
        assert planned["revision"] == profile["profile"]["revision"] and not planned["applied_live"]
        assert planned["live"] is False and planned["source_preference"] == {**selected,"state":"available"}
        assert "node_ordinal" not in planned and planned["fallback"] is None
        assert json_command(["browser","trace","design","direct.example.test"])["exit"] == "direct"
        fixture.PAC = subprocess.check_output(cli + ["browser","pac","design"])
        assert desktop("diagnostics")["state"] == "not_enabled"
        run = subprocess.Popen(cli + ["run","--browser-profile","design","--diagnostics"],
                               stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        def stop():
            if run.poll() is None:
                run.send_signal(signal.SIGINT)
                try: run.wait(8)
                except subprocess.TimeoutExpired: run.kill(); run.wait()
        cleanup.callback(stop)
        state = root / "relay.toml.observations.json"
        deadline = time.monotonic() + 15
        while not state.is_file():
            if run.poll() is not None or time.monotonic() > deadline: raise RuntimeError("owned diagnostic session did not start")
            time.sleep(.05)
        with fixture.browser(f"http://{LOOP}:{fixture.ORIGIN_PORT}/relay.pac", fixture.ORIGIN_PORT, args.playwright_chromium) as load:
            before = desktop("diagnostics")
            assert before["state"] == "observed" and before["scope"] == "relay_loopback"
            assert before["totals"] == {"upload_bytes":0,"download_bytes":0}
            assert "ORIGIN_DIRECT" in load("direct.example.test","/a")
            assert ("direct.example.test","/a") in fixture.outcomes(fixture.direct)
            assert desktop("diagnostics")["totals"] == before["totals"], "outside the listener should not be counted"
            assert "FIXTURE_PROXY" in load("proxy-only.test","/b")
            assert ("proxy-only.test","/b") in fixture.outcomes(fixture.proxied)
            after = desktop("diagnostics")
            assert after["totals"]["upload_bytes"] > 0 and after["totals"]["download_bytes"] > 0, after
            assert unexpected.empty(), "same-label unselected provider received traffic"
            primary.shutdown(); primary.server_close()
            try: page = load("proxy-only.test","/no-fallback")
            except urllib.error.URLError: page = ""  # Explicit navigation failure, e.g. HTTPError from WebDriver.
            assert "ORIGIN_DIRECT" not in page and "FIXTURE_PROXY" not in page and unexpected.empty()
            assert ("proxy-only.test","/no-fallback") not in fixture.outcomes(fixture.direct)
            assert "ORIGIN_DIRECT" in load("direct-only.test","/still-direct")
        stop()
        assert desktop("diagnostics")["state"] == "stopped"
        check = desktop("sources")
        assert next(s for s in check["sources"] if s["id"]=="work")["allowance"] == saved_plan
        assert check["selection"] == {**selected,"state":"available"} and not check["applied_live"]
        print(json.dumps({"result":"ok","same_browser":True,"sources":["home","work"],
              "selected_source":"work","desktop_saved_rules_used":True,"direct_not_observed":True,"observed_proxy_bytes":after["totals"],
              "provider_remaining_unchanged":5120,"upstream_refusal_no_fallback":True,"stopped":True}))


if __name__ == "__main__":
    main()

