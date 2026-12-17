#!/usr/bin/env python3
"""Rune interaction replay with the real companion and a real isolated Mihomo selector.

No user app/profile, external provider, machine proxy or system settings are used.
Run in the same private loopback and hosts namespaces as live_node_selection.py.
"""
import argparse
import contextlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time


def tap(at, key):
    return {"t": at, "key": key}


def run(args):
    assert {name for _, name in socket.if_nameindex()} == {"lo"}, "require loopback-only namespace"
    spec = importlib.util.spec_from_file_location("node_fixture", args.fixture)
    fx = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(fx)
    assert fx.LOOP in {record[4][0] for record in socket.getaddrinfo(fx.SELECTOR_HOST, 0, socket.AF_INET)}
    with tempfile.TemporaryDirectory(prefix="slyne-live-rune-fixture-") as td, contextlib.ExitStack() as stack:
        root = Path(td)
        home = root / "home"
        home.mkdir()
        env = {k: v for k, v in os.environ.items() if k in ("PATH", "LD_LIBRARY_PATH", "FONTCONFIG_PATH")}
        env.update(LANGUAGE="en_US", LANG="C.UTF-8", HOME=str(home), TMPDIR=str(root),
                   XDG_CONFIG_HOME=str(home), XDG_CACHE_HOME=str(home), NO_PROXY=fx.LOOP)
        gui = shutil.copy2(args.gui, root / "relay-rs-desktop")
        cli = shutil.copy2(args.cli, root / "relay-rs")
        config = root / "relay.toml"
        local = fx.serving(stack, fx.Direct, "D")
        target = local.server_address[1]
        upstream_a = fx.serving(stack, fx.Socks, "A", target).server_address[1]
        upstream_b = fx.serving(stack, fx.Socks, "B", target).server_address[1]
        listen = fx.local_port()
        config.write_text(f"port = {listen}\ncore = {json.dumps(str(args.engine))}\n")
        base = [cli, "--config", config]

        def action(op, body=None):
            r = subprocess.run([*base, "desktop", op], text=True, capture_output=True, env=env,
                               input=json.dumps(body) if body is not None else None, timeout=8)
            assert not r.stderr and r.returncode == 0, (op, r.stdout, r.stderr)
            value = json.loads(r.stdout)
            assert value["ok"], value
            return value

        def imported(source, name, port):
            f = root / (source + ".yaml")
            f.write_text(f'proxies:\n - {{name: Central, type: socks5, server: 127.0.0.1, port: {port}, udp: false}}\n')
            r = action("source-import", {"source_id": source, "label": name, "source": str(f)})
            row = next(x for x in r["sources"] if x["id"] == source)
            assert row["nodes"][0]["label"] == "Central"
            return {"source_id":source, "node_id":row["nodes"][0]["id"]}

        a = imported("work", "Work", upstream_a)
        b = imported("personal", "Personal", upstream_b)
        assert a["node_id"] != b["node_id"]
        action("node-select", a)
        action("browser-profile-save", {"id":"live-fixture","if_revision":None,"rules":[
            {"kind":"exact","domain":fx.SELECTOR_HOST,"route":"proxy"}
        ]})
        log = stack.enter_context((root / "relay.log").open("w+"))
        relay = subprocess.Popen([*base, "run", "--live-nodes", "--browser-profile", "live-fixture"],
                                 stdout=log, stderr=log, env=env)
        stack.callback(fx.stop, relay)
        deadline = time.monotonic() + 7
        while time.monotonic() < deadline and relay.poll() is None:
            if action("node-status")["state"] == "active":
                break
            time.sleep(.07)
        initial = action("node-status")
        assert initial["current"] == a and initial["state"] == "active", initial

        def replay(tag, events, seconds, during=None, theme="dark"):
            trace = root / (tag + ".steps.json")
            tree = root / (tag + ".tree.json")
            image = root / (tag + ".png")
            trace.write_text(json.dumps(events))
            argv = [gui, "--config", config, "--ui-test-companion", "--realtime", "--script", trace,
                    "--tree", tree, "--snap", image, "--at", str(seconds), "--scale", "1",
                    "--theme", theme, "--prefer", "reduce-motion"]
            with subprocess.Popen(argv, env=env, stdout=subprocess.DEVNULL) as child:
                try:
                    if during:
                        time.sleep(1.6)
                        assert child.poll() is None
                        during()
                    assert child.wait(timeout=seconds + 18) == 0
                finally:
                    if child.poll() is None:
                        child.kill()
                        child.wait()
            result = tree.read_text()
            assert "Running exit · local listener" in result, result[:1400]
            assert str(root) not in result, "private profile path escaped"
            if args.out:
                shutil.copy2(image, args.out / (tag + ".png"))
                shutil.copy2(tree, args.out / (tag + ".tree.json"))
            return result

        def node_key(key):
            return "node-" + key["source_id"] + "-" + key["node_id"]

        held_a = fx.kept(stack, listen, fx.SELECTOR_HOST, target)
        private_direct = fx.kept(stack, listen, fx.LOOP, target)
        fx.check_exit(held_a, "before-native-save", "A")
        current = replay("saved-separately", [tap(.52, "global-exit"), tap(1.40, node_key(b))], 2.5)
        assert "Node preference saved." in current and "Central · Personal" in current
        assert "Central · Work" in current and "Use now" in current
        assert action("sources")["selection"]["source_id"] == b["source_id"]
        assert action("node-status")["current"] == a
        fx.check_exit(held_a, "held-after-save-only", "A")
        fx.check_exit(private_direct, "direct-after-save-only", "D")
        fx.check_exit(fx.kept(stack, listen, fx.SELECTOR_HOST, target), "after-ui-save-only", "A")

        used = replay("applied-live", [tap(.52, "global-exit"), tap(1.40, "apply-" + node_key(b))], 2.6,
                      theme="light")
        assert "Applied to new connections." in used and "Central · Personal" in used and "Running" in used
        assert action("node-status")["current"] == b
        b_flow = fx.kept(stack, listen, fx.SELECTOR_HOST, target)
        fx.check_exit(b_flow, "new-after-native-apply", "B")
        fx.check_exit(held_a, "original-steady-after-native-apply", "A")
        fx.check_exit(private_direct, "unmatched-direct-during-switch", "D")

        # Show the GUI a verified B, switch behind it with the real CLI, and then
        # click its now-stale A control. The UI must not silently retry or claim success.
        def other_operator():
            visible = action("node-status")
            assert visible["current"] == b
            moved = action("node-apply", {"if_session": visible["session_id"], "if_current": b, "target": a})
            assert moved["current"] == a and moved["applied_live"] is True

        stale = replay("stale-running-choice", [tap(.52, "global-exit"), tap(2.75, "apply-" + node_key(a))],
                       3.8, during=other_operator)
        assert "Running selection changed. Review it before trying again." in stale
        assert "Applied to new connections." not in stale
        assert "Central · Work" in stale and "Central · Personal" in stale
        assert action("sources")["selection"]["source_id"] == b["source_id"]
        fx.check_exit(b_flow, "already-open-b-after-external-change", "B")
        fx.check_exit(fx.kept(stack, listen, fx.SELECTOR_HOST, target), "new-after-external-change", "A")

        fx.stop(relay)
        stopped = replay("stopped", [tap(.58, "global-exit")], 1.9)
        assert "Local listener stopped" in stopped and "Use now" not in stopped
        assert "Central · Personal" in stopped
        print("PASS: real Rune Nodes save/apply separation, exact live route, stale rejection and stopped UI")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("gui", "cli", "engine", "fixture"):
        parser.add_argument("--" + name, type=lambda p: Path(p).resolve(strict=True), required=True)
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    if args.out:
        args.out = args.out.resolve()
        args.out.mkdir(parents=True, exist_ok=True)
    run(args)


if __name__ == "__main__":
    main()
