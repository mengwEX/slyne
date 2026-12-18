"""Audit two genuine Slyne Preview MSIs and rehearse signed staging, never installation.

The caller supplies trusted build SHA-256 receipts. Provide paths to the pinned
offline preview_manifest publisher and the fixture-only Ed25519 signer.
Uses the stock Windows Installer API in read-only mode and an isolated local feed.
"""
import argparse
import ctypes as c
from ctypes import wintypes as w
import hashlib
import json
import os
from pathlib import Path
import re
import struct
import subprocess
import tempfile
import uuid

FAMILY = "c68b50af-07d5-4cc9-938f-372def61e483"
STABLE_FAMILY = "baa7ba5b-8e28-4f8b-89e4-cc9293212f0f"
SAME_VERSION_PROPERTY = "SLYNE_SAME_PREVIEW_VERSION"
SAME_VERSION_CONDITION = "Installed OR NOT " + SAME_VERSION_PROPERTY
SYSTEM32 = Path(os.environ["SystemRoot"]) / "System32"
MSI = c.WinDLL(str(SYSTEM32 / "msi.dll"))
U = w.UINT
P = c.POINTER


def function(name, args):
    f = getattr(MSI, name)
    f.argtypes, f.restype = args, U
    return f


open_database = function("MsiOpenDatabaseW", [w.LPCWSTR, c.c_void_p, P(U)])
open_view = function("MsiDatabaseOpenViewW", [U, w.LPCWSTR, P(U)])
execute = function("MsiViewExecute", [U, U])
fetch = function("MsiViewFetch", [U, P(U)])
get_string = function("MsiRecordGetStringW", [U, U, w.LPWSTR, P(w.DWORD)])
get_stream = function("MsiRecordReadStream", [U, U, c.c_void_p, P(w.DWORD)])
summarize = function("MsiGetSummaryInformationW", [U, w.LPCWSTR, U, P(U)])
get_summary = function(
    "MsiSummaryInfoGetPropertyW",
    [U, U, P(U), P(c.c_int), P(w.FILETIME), w.LPWSTR, P(w.DWORD)],
)
close = function("MsiCloseHandle", [U])


def checked(status, operation):
    if status:
        raise RuntimeError(f"read-only MSI {operation}: {status}")


def quote(column):
    return chr(96) + column + chr(96)


def query(db, sql):
    view = U()
    checked(open_view(db, sql, c.byref(view)), "open view")
    try:
        checked(execute(view, 0), "execute view")
        while True:
            record = U()
            status = fetch(view, c.byref(record))
            if status == 259:
                return
            checked(status, "read record")
            try:
                yield record
            finally:
                close(record)
    finally:
        close(view)


def table(db, name, columns):
    columns = columns.split()
    sql = f"SELECT {', '.join(map(quote, columns))} FROM {quote(name)}"
    result = []
    for record in query(db, sql):
        row = {}
        for field, column in enumerate(columns, 1):
            size = w.DWORD(2048)
            buffer = c.create_unicode_buffer(size.value)
            checked(get_string(record, field, buffer, c.byref(size)), f"{name}.{column}")
            row[column] = buffer.value
        result.append(row)
    return result


def summary(db, field):
    handle = U()
    checked(summarize(db, None, 0, c.byref(handle)), "open summary")
    try:
        kind, value, size = U(), c.c_int(), w.DWORD(2048)
        text = c.create_unicode_buffer(size.value)
        checked(
            get_summary(handle, field, c.byref(kind), c.byref(value), None, text, c.byref(size)),
            f"summary {field}",
        )
        return value.value if kind.value == 3 else text.value
    finally:
        close(handle)


def cabinet(db, name, path):
    assert re.fullmatch(r"[A-Za-z0-9_.-]{1,80}", name)
    sql = f"SELECT {quote('Data')} FROM {quote('_Streams')} WHERE {quote('Name')} = '{name}'"
    seen = False
    for record in query(db, sql):
        assert not seen
        seen = True
        with path.open("xb") as out:
            while True:
                buffer = c.create_string_buffer(65536)
                size = w.DWORD(len(buffer))
                checked(get_stream(record, 1, buffer, c.byref(size)), "read embedded cabinet")
                if not size.value:
                    break
                assert out.tell() + size.value < 128 * 1024 * 1024
                out.write(buffer.raw[:size.value])
    assert seen
    with path.open("rb") as f:
        assert f.read(4) == b"MSCF"


def invoke(exe, args, cwd, data=None, succeed=True):
    p = subprocess.run(
        [str(exe), *map(str, args)], input=data if data is not None else b"",
        capture_output=True, cwd=cwd, timeout=40, creationflags=subprocess.CREATE_NO_WINDOW,
    )
    assert (p.returncode == 0) is succeed, (exe.name, p.returncode, p.stderr[-800:], p.stdout[-800:])
    return p


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def family(s):
    return str(uuid.UUID(s.strip("{}")))


def version(s):
    values = tuple(map(int, s.split(".")))
    assert len(values) == 3 and s == ".".join(map(str, values))
    return values


def matches(row, ver):
    bits = int(row["Attributes"])
    lo = version(row["VersionMin"]) if row["VersionMin"] else None
    hi = version(row["VersionMax"]) if row["VersionMax"] else None
    return (lo is None or ver > lo or (ver == lo and bits & 256)) and (
        hi is None or ver < hi or (ver == hi and bits & 512)
    )


def same_version_gate(db, properties, upgrades, conditions, execute_sequence, template_version):
    """Verify the MSI itself blocks a different ProductCode at equal version."""
    exact = [row for row in upgrades if row["ActionProperty"] == SAME_VERSION_PROPERTY]
    assert len(exact) == 1, "missing or repeated same-version detection"
    same = exact[0]
    assert family(same["UpgradeCode"]) == FAMILY
    assert same["VersionMin"] == same["VersionMax"] == template_version
    bits = int(same["Attributes"])
    # OnlyDetect + inclusive minimum + inclusive maximum. No language or removal filter.
    assert bits & (2 | 256 | 512) == (2 | 256 | 512)
    assert not same["Remove"] and not same["Language"]
    assert SAME_VERSION_PROPERTY in properties["SecureCustomProperties"].split(";")
    equal = version(template_version)
    assert [row["ActionProperty"] for row in upgrades if matches(row, equal)] == [SAME_VERSION_PROPERTY]
    assert SAME_VERSION_CONDITION in conditions, "missing same-version launch condition"
    assert (
        execute_sequence["FindRelatedProducts"] < execute_sequence["LaunchConditions"]
        < execute_sequence["InstallInitialize"]
    ), "silent/execute installs must detect the collision before modifying anything"
    ui_sequence = {
        row["Action"]: int(row["Sequence"])
        for row in table(db, "InstallUISequence", "Action Sequence")
    }
    if "LaunchConditions" in ui_sequence:
        assert ui_sequence["FindRelatedProducts"] < ui_sequence["LaunchConditions"]
    return True


def inspect(path, dest, expected_version, expected_sha, expected_payloads,
            *, require_same_version_gate=False):
    assert path.name == f"relay-rs-{expected_version}-windows-x64-desktop-preview.msi"
    assert sha(path) == expected_sha
    db = U()
    package = dest / "payload.cab"
    checked(open_database(str(path), None, c.byref(db)), "open database (READONLY)")
    try:
        tables = {r["Name"] for r in table(db, "_Tables", "Name")}
        assert not {
            "CustomAction", "Environment", "ServiceInstall", "ServiceControl",
            "RemoveRegistry", "IniFile", "RemoveIniFile", "MoveFile", "DuplicateFile",
        } & tables
        p = {x["Property"]: x["Value"] for x in table(db, "Property", "Property Value")}
        assert p["ProductName"] == "Slyne Preview" and p["ProductVersion"] == expected_version
        assert p["ARPPRODUCTICON"] == "RelayMark.ico"
        assert table(db, "Icon", "Name") == [{"Name": "RelayMark.ico"}]
        assert p.get("ALLUSERS", "") == "" or (
            p.get("ALLUSERS") == "2" and p.get("MSIINSTALLPERUSER") == "1"
        )
        assert not p.get("DISABLEROLLBACK")
        assert family(p["UpgradeCode"]) == FAMILY != STABLE_FAMILY
        platform = summary(db, 7)
        assert platform.split(";")[0].lower() == "x64"
        assert summary(db, 15) & 8, "package is not marked non-elevated"
        package_code = family(summary(db, 9))
        dirs = {row["Directory"]: row for row in table(db, "Directory", "Directory Directory_Parent DefaultDir")}
        assert dirs["INSTALLFOLDER"]["Directory_Parent"] == "LocalAppDataFolder"
        assert dirs["INSTALLFOLDER"]["DefaultDir"].split("|")[-1] == "Relay RS Preview"
        assert dirs["RelayStartMenu"]["Directory_Parent"] == "ProgramMenuFolder"
        registry = table(db, "Registry", "Root Key Name Value Component_")
        assert {r["Name"] for r in registry} == {"InstallFolder", "DesktopShortcut"}
        assert len(registry) == 2 and all(r["Root"] == "1" and r["Key"] == "Software\\RelayRSPreview" for r in registry)
        components = table(db, "Component", "Component ComponentId Directory_ Attributes KeyPath")
        assert {r["Component"] for r in components} == {"RelayCommand", "RelayWindow", "DesktopShortcut"}
        assert all(int(r["Attributes"]) & 256 for r in components)
        shortcuts = table(db, "Shortcut", "Shortcut Directory_ Name Target Component_")
        assert len(shortcuts) == 1 and shortcuts[0]["Target"] == "[#DesktopExe]"
        removes = table(db, "RemoveFile", "FileName DirProperty InstallMode")
        assert {r["DirProperty"] for r in removes} == {"INSTALLFOLDER", "RelayStartMenu"}
        assert len(removes) == 2 and all(not r["FileName"] and r["InstallMode"] == "2" for r in removes)
        sequence = {r["Action"]: int(r["Sequence"]) for r in table(db, "InstallExecuteSequence", "Action Sequence")}
        order = {k: sequence[k] for k in (
            "FindRelatedProducts", "InstallInitialize", "RemoveExistingProducts", "InstallFiles", "InstallFinalize"
        )}
        assert (
            order["FindRelatedProducts"] < order["InstallInitialize"] < order["RemoveExistingProducts"]
            < order["InstallFiles"] < order["InstallFinalize"]
        )
        assert not ("DisableRollback" in sequence)
        upgrades = table(db, "Upgrade", "UpgradeCode VersionMin VersionMax Attributes Language Remove ActionProperty")
        assert {family(r["UpgradeCode"]) for r in upgrades} == {FAMILY}
        conditions = {r["Condition"] for r in table(db, "LaunchCondition", "Condition")}
        assert any("WIX_DOWNGRADE_DETECTED" in condition for condition in conditions)
        checked_equal_version_gate = False
        if require_same_version_gate:
            checked_equal_version_gate = same_version_gate(
                db, p, upgrades, conditions, sequence, expected_version,
            )
        rows = table(db, "File", "File FileName FileSize")
        assert {r["File"] for r in rows} == {"RelayExe", "DesktopExe"}
        media = table(db, "Media", "Cabinet")
        assert len(media) == 1 and media[0]["Cabinet"].startswith("#")
        cabinet(db, media[0]["Cabinet"][1:], package)
    finally:
        close(db)

    cli = None
    names = {"RelayExe": "relay-rs.exe", "DesktopExe": "relay-rs-desktop.exe"}
    payload = {}
    for row in rows:
        item, filename = row["File"], names[row["File"]]
        assert row["FileName"].split("|")[-1].lower() == filename
        invoke(SYSTEM32 / "expand.exe", [f"-F:{item}", package, dest], dest)
        src = dest / item
        assert src.stat().st_size == int(row["FileSize"])
        with src.open("rb") as f:
            head = f.read(4096)
        ofs = struct.unpack_from("<I", head, 0x3C)[0]
        assert head[:2] == b"MZ" and head[ofs:ofs + 4] == b"PE\0\0"
        assert struct.unpack_from("<H", head, ofs + 4)[0] == 0x8664
        payload[filename] = sha(src)
        assert payload[filename] == expected_payloads[filename]
        if item == "RelayExe":
            cli = src.rename(dest / filename)
        else:
            read_icons = c.WinDLL(str(SYSTEM32 / "shell32.dll")).ExtractIconExW
            read_icons.argtypes = [w.LPCWSTR, c.c_int, c.c_void_p, c.c_void_p, U]
            read_icons.restype = U
            real_gui = src.rename(dest / filename)
            icon_count = read_icons(str(real_gui), -1, None, None, 0)
            assert 0 < icon_count < 0xFFFFFFFF
    return {
        "version": expected_version, "msi_sha256": expected_sha, "bytes": path.stat().st_size,
        "product_code": family(p["ProductCode"]), "package_code": package_code,
        "sequence": order, "template": platform, "upgrade_code": FAMILY, "payload": payload,
        "desktop_executable_icon_count": icon_count,
        "same_version_different_product_code_gate_checked": checked_equal_version_gate,
    }, components, upgrades, cli


def companion(cli, directory, command, path=None, succeed=True):
    config = directory / "relay.toml"
    params = ["--config", config, "desktop", command]
    data = None if path is None else json.dumps({"path": str(path)}).encode()
    result = invoke(cli, params, directory, data, succeed)
    assert not result.stderr, result.stderr[-600:]
    return json.loads(result.stdout)


def walk(args, dest):
    old_dir, new_dir, profile = [dest / name for name in ("old", "new", "profile")]
    for folder in (old_dir, new_dir, profile):
        folder.mkdir()
    old, ci_old, _, old_cli = inspect(
        args.old_msi, old_dir, args.old_version, args.old_sha,
        {"relay-rs.exe": args.old_cli_sha, "relay-rs-desktop.exe": args.old_gui_sha},
    )
    new, ci_new, u_new, new_cli = inspect(
        args.new_msi, new_dir, args.new_version, args.new_sha,
        {"relay-rs.exe": args.new_cli_sha, "relay-rs-desktop.exe": args.new_gui_sha},
        require_same_version_gate=True,
    )
    assert old["product_code"] != new["product_code"]
    assert old["package_code"] != new["package_code"]
    assert old["sequence"] == new["sequence"]
    assert sorted(ci_old, key=lambda row: row["Component"]) == sorted(ci_new, key=lambda row: row["Component"])
    removal = [r for r in u_new if not int(r["Attributes"]) & 2]
    assert len(removal) == 1 and not removal[0]["Remove"]
    assert matches(removal[0], version(args.old_version))
    assert not matches(removal[0], version(args.new_version))
    newer_than_candidate = (*version(args.new_version)[:2], version(args.new_version)[2] + 1)
    assert [r["ActionProperty"] for r in u_new if matches(r, newer_than_candidate)] == ["WIX_DOWNGRADE_DETECTED"]

    native_help = invoke(new_cli, ["desktop", "--help"], profile).stdout.decode("utf-8")
    assert "node-status" in native_help and "node-apply" in native_help

    # No feed configured by default, no sockets or network service involved.
    for cli, version_now in ((old_cli, args.old_version), (new_cli, args.new_version)):
        idle = companion(cli, profile, "update-check")
        assert idle["update_state"] == "not_configured" and idle["current_version"] == version_now
    doc, sig, signed = [profile / f for f in ("offer.json", "fixture.sig", "signed-offer.json")]
    bad, bad_sig = [profile / f for f in ("wrong-channel.json", "wrong-channel.sig")]
    prepare = ["prepare", "--msi", args.new_msi, "--expected-sha256"]
    invoke(args.publisher, [*prepare, "00" * 32, "--after", args.old_version, "--out", doc], profile, succeed=False)
    invoke(args.publisher, [*prepare, args.new_sha, "--after", args.new_version, "--out", doc], profile, succeed=False)
    assert not doc.exists()
    invoke(args.publisher, [*prepare, args.new_sha, "--after", args.old_version, "--out", doc], profile)
    data = json.loads(doc.read_bytes())
    assert data == {
        "schema": 1, "channel": "preview", "target": "windows-x64-msi",
        "upgrade_code": FAMILY, "version": args.new_version, "installer_name": args.new_msi.name,
        "installer_sha256": args.new_sha, "installer_size": new["bytes"],
    }
    bad.write_bytes(json.dumps({**data, "channel": "stable"}, separators=(",", ":")).encode())
    key = invoke(args.fixture_signer, [doc, sig, bad, bad_sig], profile).stdout.decode().strip()
    assert re.fullmatch(r"[0-9a-f]{64}", key)
    seal = ["seal", "--document"]
    invoke(args.publisher, [*seal, bad, "--signature", bad_sig, "--public-key", key, "--out", signed], profile, succeed=False)
    assert not signed.exists()
    invoke(args.publisher, [*seal, doc, "--signature", sig, "--public-key", key, "--out", signed], profile)
    original_offer = signed.read_bytes()

    def trust(pubkey):
        (profile / "update.toml").write_text(
            "manifest = " + json.dumps(str(signed)) + "\npublisher_public_key = " + json.dumps(pubkey) + "\n",
            encoding="utf-8",
        )

    trust(key)
    avail = companion(old_cli, profile, "update-check")
    assert avail["update_state"] == "available" and avail["current_version"] == args.old_version
    assert avail["available_version"] == args.new_version and avail["auto_install"] is False
    assert not (profile / "verified-updates").exists()
    assert companion(new_cli, profile, "update-check")["update_state"] == "current"
    assert companion(new_cli, profile, "update-stage", args.new_msi, succeed=False)["error"] == "installer_is_not_a_newer_version"
    assert not (profile / "verified-updates").exists()

    stage = companion(old_cli, profile, "update-stage", args.new_msi)
    assert stage["update_state"] == "verified" and stage["auto_install"] is False
    output = Path(stage["staged_installer"]).resolve(strict=True)
    assert output.parent == profile / "verified-updates" and output.name == args.new_msi.name
    assert sha(output) == args.new_sha
    assert companion(old_cli, profile, "update-stage", args.new_msi) == stage

    bad_package_dir = dest / "rejected"
    bad_package_dir.mkdir()
    wrong_msi = bad_package_dir / args.new_msi.name
    changed = bytearray(args.new_msi.read_bytes())
    changed[len(changed) // 2] ^= 1
    wrong_msi.write_bytes(changed)
    assert companion(old_cli, profile, "update-stage", wrong_msi, succeed=False)["error"] == "installer_hash_mismatch"
    assert sha(output) == args.new_sha
    trust("00" * 32)
    assert companion(old_cli, profile, "update-check", succeed=False)["error"] == "invalid_update_signature"
    trust(key)
    signed.write_text(json.dumps({"document": bad.read_text("utf-8"), "signature": bad_sig.read_bytes().hex()}), encoding="utf-8")
    assert companion(old_cli, profile, "update-check", succeed=False)["error"] == "wrong_update_package"
    signed.write_bytes(original_offer)
    assert companion(old_cli, profile, "update-check") == avail
    assert not (profile / "relay.toml").exists()
    assert sha(args.old_msi) == args.old_sha and sha(args.new_msi) == args.new_sha
    return {
        "previous": old, "candidate": new, "publisher_sha256": sha(args.publisher),
        "checks": {
            "candidate_rollback_schedule_metadata": True, "per_user_same_upgrade_family": True,
            "same_version_different_product_code_gate_checked": new["same_version_different_product_code_gate_checked"],
            "old_real_companion_staged_exact_candidate": True, "new_real_companion_equal_version_rejected": True,
            "packaged_candidate_companion_has_live_node_commands": True,
            "wrong_channel_key_and_package_tamper_rejected": True, "previous_staged_bytes_preserved": True,
        },
        "actual_install_or_rollback_executed": False, "production_signing_or_feed": False,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("old-msi", "new-msi", "publisher", "fixture-signer", "scratch"):
        parser.add_argument("--" + arg, type=lambda s: Path(s).resolve(strict=True), required=True)
    for arg in ("old-version", "old-sha", "old-cli-sha", "old-gui-sha",
                "new-version", "new-sha", "new-cli-sha", "new-gui-sha"):
        parser.add_argument("--" + arg, required=True)
    args = parser.parse_args()
    assert version(args.old_version) < version(args.new_version)
    with tempfile.TemporaryDirectory(prefix="slyne-gate-", dir=args.scratch) as d:
        report = walk(args, Path(d).resolve(strict=True))
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("run without Python optimizations; validation uses assertions")
    main()
