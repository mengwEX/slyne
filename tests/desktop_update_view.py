#!/usr/bin/env python3
"""Click the real native Settings button with the ordinary Linux companion. No test shim or feed."""
import argparse, json, os, subprocess, tempfile
from pathlib import Path

def main(gui,cli):
    with tempfile.TemporaryDirectory(prefix="slyne-update-view-") as tmp:
        root=Path(tmp);app=root/"relay-rs-desktop";cmd=root/"relay-rs"
        import shutil
        for target,original in [(app,gui),(cmd,cli)]:
            try: os.link(original.resolve(),target)
            except OSError: shutil.copy2(original,target)
        cfg=root/"relay.toml";cfg.write_text('core="/never-launched"\n')
        def replay(checked):
            script=root/"script.json";tree=root/"tree.json"
            events=[{"t":0.3,"key":"nav-settings"},{"t":0.8,"key":"settings-updates"}]
            if checked:events.append({"t":1.3,"key":"check-update"})
            script.write_text(json.dumps(events))
            subprocess.run([app,"--config",cfg,"--ui-test-companion","--realtime","--script",script,"--tree",tree,"--at","2.5","--theme","light"],check=True,capture_output=True,timeout=12,env={**os.environ,"LANGUAGE":"en","LANG":"C.UTF-8"})
            return tree.read_text()
        first=replay(False)
        assert "Installing an update is always manual" in first and "check-update" in first
        second=replay(True)
        receipt=json.loads(subprocess.check_output([cmd,"--config",cfg,"desktop","update-check"],text=True))
        # An unpackaged runner should not activate Debian updates. A runner with the matching
        # desktop DEB installed has real package identity, but this fresh config has no feed.
        expected={
            "unsupported_install":"This installation does not support verified staging.",
            "not_configured":"No trusted update feed configured. No network request was made.",
        }
        assert receipt["ok"] and not receipt["auto_install"] and receipt["update_state"] in expected
        assert expected[receipt["update_state"]] in second and "stage-update" not in second
        assert not (root/"verified-updates").exists() and not (root/"update.toml").exists()
        print("PASS: native Settings opens without a check, and an explicit click consumes the actual package-check CLI receipt. No install, feed or staged file.")
if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("gui",type=Path);p.add_argument("cli",type=Path)
    a=p.parse_args();main(a.gui,a.cli)

