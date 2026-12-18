"""Exercise the real same-version MSI gate on a clean GitHub-hosted Windows runner.

The supplied fixture has a different product code, the same Preview version and
family, and different payload bytes. The real dist MSI, not the fixture, is
the package that must be rejected. This test deliberately installs only its
known fixture; it is not a command to run on a workstation.
"""
import argparse
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import subprocess
import tempfile


def require_disposable_runner():
    expected = {
        "GITHUB_ACTIONS": "true",
        "RUNNER_ENVIRONMENT": "github-hosted",
        "RUNNER_OS": "Windows",
    }
    if os.name != "nt" or any(os.environ.get(k) != v for k, v in expected.items()):
        raise SystemExit("The MSI collision test requires a disposable GitHub-hosted Windows runner.")
    if not __debug__:
        raise SystemExit("Run the MSI collision test without Python optimizations.")


def read_identity(api, package, require_gate):
    db = api.U()
    api.checked(api.open_database(str(package), None, c.byref(db)), "open MSI read-only")
    try:
        props = {r["Property"]: r["Value"] for r in api.table(db, "Property", "Property Value")}
        assert props["ProductName"] == "Slyne Preview"
        assert api.family(props["UpgradeCode"]) == api.FAMILY
        assert props.get("ALLUSERS", "") == "" or (
            props.get("ALLUSERS") == "2" and props.get("MSIINSTALLPERUSER") == "1"
        ), "fixture and release must share per-user context"
        assert api.summary(db, 15) & 8, "expected non-elevated per-user authoring"
        msg = None
        if require_gate:
            upgrades = api.table(db, "Upgrade", "UpgradeCode VersionMin VersionMax Attributes Language Remove ActionProperty")
            messages = {r["Condition"]: r["Description"] for r in api.table(db, "LaunchCondition", "Condition Description")}
            execute = {r["Action"]: int(r["Sequence"]) for r in api.table(db, "InstallExecuteSequence", "Action Sequence")}
            assert api.same_version_gate(db, props, upgrades, messages, execute, props["ProductVersion"])
            msg = messages[api.SAME_VERSION_CONDITION]
            assert msg, "expected a human-readable launch condition"
        return props["ProductCode"], props["ProductVersion"], msg
    finally:
        api.close(db)


def verify(api, args, temp):
    current, version, refusal = read_identity(api, args.candidate_msi, require_gate=True)
    fixture, other_version, _ = read_identity(api, args.fixture_msi, require_gate=False)
    assert version == other_version and api.family(current) != api.family(fixture)
    observe = api.MSI.MsiQueryProductStateW
    observe.argtypes = [w.LPCWSTR]
    observe.restype = c.c_int
    unknown, present = -1, 5
    folder = Path(os.environ["LOCALAPPDATA"]) / "Relay RS Preview"
    files = (folder / "relay-rs.exe", folder / "relay-rs-desktop.exe")
    assert observe(current) == observe(fixture) == unknown and not folder.exists(), "runner Preview scope is not clean"
    expected = tuple(map(api.sha, (args.fixture_cli, args.fixture_gui)))
    new_payloads = tuple(map(api.sha, (args.candidate_cli, args.candidate_gui)))
    assert all(a != b for a, b in zip(expected, new_payloads)), "the collision fixture must be byte-distinct"
    before_candidate = api.sha(args.candidate_msi)

    def installer(action, source, label):
        log = temp / (label + ".log")
        proc = subprocess.run(
            [str(api.SYSTEM32 / "msiexec.exe"), action, str(source), "/qn", "/norestart", "/l*v", str(log)],
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            creationflags=subprocess.CREATE_NO_WINDOW, timeout=120,
        )
        return proc.returncode, log

    try:
        code, _ = installer("/i", args.fixture_msi, "collision-install-fixture")
        assert code == 0 and observe(fixture) == present and observe(current) == unknown, (
            "failed to install only the isolated fixture", code,
        )
        before = tuple(map(api.sha, files))
        assert before == expected, "the MSI did not install the intended reference payloads"
        code, log = installer("/i", args.candidate_msi, "collision-reject-candidate")
        raw = log.read_bytes()
        assert code == 1603 and any(refusal.encode(enc) in raw for enc in ("utf-8", "utf-16-le", "utf-16-be")), (
            "candidate was not rejected by its own equal-version launch condition", code,
        )
        assert observe(fixture) == present and observe(current) == unknown, "candidate changed product registration"
        assert tuple(map(api.sha, files)) == before, "candidate replaced existing files"
        assert api.sha(args.candidate_msi) == before_candidate, "tested candidate bytes changed"
    finally:
        failures = []
        # Preflight proved both codes absent. Clean either exact test product even if
        # a regression wrongly installed the candidate. Never remove other packages.
        for product, label in ((current, "candidate"), (fixture, "fixture")):
            try:
                if observe(product) != unknown:
                    code, _ = installer("/x", product, "collision-clean-" + label)
                    if code != 0 or observe(product) != unknown:
                        failures.append(f"{label} cleanup exit {code}")
            except (OSError, subprocess.SubprocessError) as err:
                failures.append(f"{label} cleanup: {err}")
        if failures:
            raise RuntimeError("; ".join(failures))
        assert all(not p.exists() for p in files), "fixture binaries remained after uninstall"
    return {
        "candidate_msi_sha256": before_candidate, "version": version,
        "candidate_product_code": current, "fixture_product_code": fixture,
        "explicit_equal_version_refusal": True, "existing_product_and_binaries_preserved": True,
        "fixture_removed_by_own_product_code": True,
    }


def main():
    require_disposable_runner()
    import windows_preview_validation as api

    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("candidate-msi", "fixture-msi", "candidate-cli", "candidate-gui", "fixture-cli", "fixture-gui"):
        parser.add_argument("--" + name, required=True, type=lambda s: Path(s).resolve(strict=True))
    args = parser.parse_args()
    runner_temp = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    dist = (Path(os.environ["GITHUB_WORKSPACE"]) / "dist").resolve(strict=True)
    assert args.candidate_msi.parent == dist and args.fixture_msi.parent == runner_temp
    with tempfile.TemporaryDirectory(prefix="slyne-msi-collision-", dir=runner_temp) as path:
        print(json.dumps(verify(api, args, Path(path)), indent=2))


if __name__ == "__main__":
    main()
