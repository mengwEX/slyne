#!/usr/bin/env python3
"""Run isolated real-desktop-companion coverage via Rune input-event replay on Linux.

Usage: python3 tests/desktop_workspace_ui.py PATH_TO_PREVIEW_GUI PATH_TO_CLI
The GUI binary must have been built with desktop's 'preview' feature; no core is
launched. The UI calls the actual adjacent CLI with a temporary absolute config.
Rune represents user actions and native file-dialog results via its replay events.
"""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory


def run_test(gui, cli, root):
    relay = root / "relay-rs"
    desktop = root / "relay-rs-desktop"
    shutil.copy2(cli, relay)
    shutil.copy2(gui, desktop)
    config = root / "relay.toml"
    config.write_text('core = "/never-launched-relay-fixture-core"\n')
    app = root / "RelayFixtureApp"
    shutil.copy2("/bin/true", app)

    def query(action):
        return json.loads(subprocess.check_output(
            [relay, "--config", config, "desktop", action], timeout=8
        ))

    def save_fixture(name, nodes):
        dest = root / name
        dest.write_text(json.dumps({"proxies": [
            {"name": label, "type": "socks5", "server": "127.0.0.1", "port": port, "udp": False}
            for label, port in nodes
        ]}))
        return dest

    def replay(name, events, seconds):
        script = root / (name + ".script.json")
        script.write_text(json.dumps(events))
        tree = root / (name + ".tree.json")
        subprocess.run([
            desktop, "--config", config, "--ui-test-companion", "--realtime",
            "--script", script, "--tree", tree, "--snap", root / (name + ".png"),
            "--at", str(seconds), "--scale", "1"
        ], check=True, timeout=20, env={**os.environ, "LANGUAGE": "en_US", "LANG": "C.UTF-8"})
        return tree.read_text()

    def tap(t, key):
        return {"t": t, "key": key}

    def type_text(t, value):
        return {"t": t, "type": "type", "text": value}

    def file_response(t, path):
        return {"t": t, "type": "file-dialog", "path": str(path)}

    work_file = save_fixture("work.json", [("Central", 30123)])
    personal_file = save_fixture("personal.json", [("Central", 30124)])
    first_tree = replay("sources", [
        tap(.15, "nav-sources"), tap(.60, "source-label"), type_text(.80, "Work"),
        tap(1.20, "source-file-add"), file_response(1.45, work_file),
        tap(2.20, "new-source"), tap(2.50, "source-label"), type_text(2.70, "Personal"),
        tap(3.20, "source-file-add"), file_response(3.60, personal_file),
        {"t": 4.4, "type": "tap", "x": 840, "y": 180}
    ], 5.2)
    original = query("sources")
    sources = {s["label"]: s for s in original["sources"]}
    assert sorted(sources) == ["Personal", "Work"]
    work, personal = sources["Work"], sources["Personal"]
    assert work["nodes"][0]["label"] == personal["nodes"][0]["label"] == "Central"
    assert work["nodes"][0]["id"] != personal["nodes"][0]["id"]
    assert original["selection"] == {
        "source_id": personal["id"], "node_id": personal["nodes"][0]["id"], "state": "available"
    }
    assert original["applied_live"] is False and "Node preference saved." in first_tree

    work_updated = save_fixture("work-updated.json", [("Renamed Central", 30123), ("East", 30125)])
    log_tree = replay("logs", [
        tap(.15, "nav-sources"), tap(.65, "source-" + work["id"]),
        tap(1.05, "refresh-source-file"), file_response(1.40, work_updated),
        tap(2.10, "nav-rules"), tap(2.45, "add-app"), file_response(2.80, app),
        tap(3.55, "nav-activity"), tap(3.90, "activity-logs")
    ], 4.5)
    updated = query("sources")
    assert updated["selection"] == original["selection"]
    new_work = next(s for s in updated["sources"] if s["id"] == work["id"])
    assert {n["label"] for n in new_work["nodes"]} == {"Renamed Central", "East"}
    assert next(n["id"] for n in new_work["nodes"] if n["label"] == "Renamed Central") == work["nodes"][0]["id"]
    assert any(a["path"] == str(app) and a["selected"] for a in query("apps")["apps"])
    assert "Source saved." in log_tree and "Selection saved." in log_tree
    print("PASS: two sources, duplicate display names, exact preference, isolated refresh, saved app, and real session log")


if __name__ == "__main__":
    gui, cli = map(lambda p: Path(p).resolve(), sys.argv[1:3])
    with TemporaryDirectory(prefix="relay-desktop-fixture-") as directory:
        run_test(gui, cli, Path(directory))
