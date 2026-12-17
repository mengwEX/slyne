use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use tempfile::tempdir;

fn desktop(cfg: &Path, action: &str, input: Option<Value>) -> (bool, Value) {
    let mut run = Command::new(env!("CARGO_BIN_EXE_relay-rs"))
        .arg("--config")
        .arg(cfg)
        .args(["desktop", action])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(input) = input {
        run.stdin
            .take()
            .unwrap()
            .write_all(input.to_string().as_bytes())
            .unwrap();
    }
    let result = run.wait_with_output().unwrap();
    assert!(result.stderr.is_empty());
    let reply = serde_json::from_slice::<Value>(&result.stdout).unwrap();
    assert_eq!(reply["ok"], result.status.success());
    (result.status.success(), reply)
}

fn read(profile: &Path) -> Value {
    let (ok, r) = desktop(profile, "engine-status", None);
    assert!(ok, "{r}");
    let s = &r["engine_setup"];
    assert_eq!(s["scope"], "explicit_local_engine_setting");
    assert_eq!(s["metadata_only"], true);
    assert_eq!(s["compatibility_checked"], false);
    assert_eq!(s["executed"], false);
    assert_eq!(s["applied_live"], false);
    s.clone()
}

fn fixture(path: &Path, executable: bool) -> PathBuf {
    // An executable with a visible side effect verifies that no metadata operation
    // tries even a version probe. It is never passed to run/check.
    fs::write(
        path,
        b"#!/bin/sh\nprintf '%s' started > \"$0.ran\"\nexit 2\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            path,
            fs::Permissions::from_mode(if executable { 0o700 } else { 0o600 }),
        )
        .unwrap();
    }
    #[cfg(not(unix))]
    let _ = executable;
    path.to_path_buf()
}

#[test]
fn first_use_saves_a_file_only_without_executing_it() {
    let td = tempdir().unwrap();
    let profile = td.path().join("relay.toml");
    let empty = read(&profile);
    assert_eq!(empty["state"], "not_selected");
    assert!(!profile.exists() && !td.path().join("relay.toml.lock").exists());

    let saved_other = "# untouched line\nport = 19077 # untouched\n\n[browser_profiles.work]\nrules = [] # untouched\n";
    fs::write(&profile, saved_other).unwrap();
    let engine = fixture(&td.path().join("Fixture Engine.exe"), true);
    let witness = td.path().join("Fixture Engine.exe.ran");
    let (ok, saved) = desktop(
        &profile,
        "engine-set",
        Some(json!({
            "path":engine, "if_revision":empty["revision"],
        })),
    );
    assert!(ok, "{saved}");
    assert_eq!(saved["engine_setup"]["state"], "file_present");
    assert_eq!(saved["engine_setup"]["changed"], true);
    assert_eq!(saved["engine_setup"]["executed"], false);
    assert_eq!(saved["engine_setup"]["applied_live"], false);
    assert_ne!(saved["engine_setup"]["revision"], empty["revision"]);
    assert!(!saved.to_string().contains("Fixture Engine.exe") && !witness.exists());
    let written = fs::read_to_string(&profile).unwrap();
    assert!(
        written.contains("port = 19077 # untouched")
            && written.contains("[browser_profiles.work]\nrules = [] # untouched")
    );
    let actual: toml::Value = written.parse().unwrap();
    assert_eq!(actual["core"].as_str(), engine.to_str());
    let setting = read(&profile);
    assert_eq!(setting["state"], "file_present");
    let (_, status) = desktop(&profile, "status", None);
    assert_eq!(status["engine_setup"], setting);
    assert_eq!(status["mode"], "unavailable");
    assert_eq!(status["running"], false);

    let (ok, unchanged) = desktop(
        &profile,
        "engine-set",
        Some(json!({
            "path":engine, "if_revision":setting["revision"],
        })),
    );
    assert!(ok && unchanged["engine_setup"]["changed"] == false);
    assert_eq!(fs::read_to_string(&profile).unwrap(), written);
    let (ok, blocked) = desktop(&profile, "start", None);
    assert!(!ok, "{blocked}");
    assert!(
        !witness.exists(),
        "setup or blocked Start executed the selected fixture"
    );
    fs::remove_file(&engine).unwrap();
    assert_eq!(read(&profile)["state"], "file_missing");
    assert_eq!(fs::read_to_string(&profile).unwrap(), written);
}

#[test]
fn setting_checks_preserve_manual_rules_and_reject_a_stale_or_wrong_path() {
    let td = tempdir().unwrap();
    let profile = td.path().join("relay.toml");
    let original =
        "core = 'mihomo' # legacy path lookup remains available to explicit run\nport = 39000\n";
    fs::write(&profile, original).unwrap();
    let legacy = read(&profile);
    assert_eq!(legacy["state"], "command_unchecked");
    assert_eq!(fs::read_to_string(&profile).unwrap(), original);

    let first = fixture(&td.path().join("Fixture One.exe"), true);
    let second = fixture(&td.path().join("Fixture Two.exe"), true);
    let missing = td.path().join("Missing.exe");
    let dir = td.path().join("Directory.exe");
    fs::create_dir(&dir).unwrap();
    let negative = [
        (PathBuf::from("invalid.exe"), "engine_invalid_path"),
        (dir, "engine_file_not_executable"),
        (missing, "engine_file_missing"),
    ];
    for (path, expected) in negative {
        let (ok, result) = desktop(
            &profile,
            "engine-set",
            Some(json!({"path":path,"if_revision":legacy["revision"]})),
        );
        assert!(!ok && result["error"] == expected, "{result}");
        assert_eq!(fs::read_to_string(&profile).unwrap(), original);
    }
    #[cfg(unix)]
    {
        let no_exec = fixture(&td.path().join("Non executable.exe"), false);
        let (ok, result) = desktop(
            &profile,
            "engine-set",
            Some(json!({"path":no_exec,"if_revision":legacy["revision"]})),
        );
        assert!(!ok && result["error"] == "engine_file_not_executable");
    }
    let (ok, result) = desktop(
        &profile,
        "engine-set",
        Some(json!({"path":first,"if_revision":legacy["revision"]})),
    );
    assert!(ok, "{result}");
    let written = fs::read_to_string(&profile).unwrap();
    assert!(written.contains("# legacy path lookup remains available to explicit run"));
    let (ok, result) = desktop(
        &profile,
        "engine-set",
        Some(json!({"path":second,"if_revision":legacy["revision"]})),
    );
    assert!(!ok && result["error"] == "engine_selection_changed");
    assert_eq!(fs::read_to_string(&profile).unwrap(), written);
    assert!(
        !td.path().join("Fixture One.exe.ran").exists()
            && !td.path().join("Fixture Two.exe.ran").exists()
    );
}

#[cfg(unix)]
#[test]
fn explicit_save_does_not_replace_a_linked_profile_or_its_target() {
    let td = tempdir().unwrap();
    let target = td.path().join("shared.toml");
    fs::write(&target, "port = 38002\n").unwrap();
    let profile = td.path().join("linked.toml");
    std::os::unix::fs::symlink(&target, &profile).unwrap();
    let state = read(&profile);
    let program = fixture(&td.path().join("Local engine.exe"), true);
    let (ok, reply) = desktop(
        &profile,
        "engine-set",
        Some(json!({"path":program,"if_revision":state["revision"]})),
    );
    assert!(
        !ok && reply["error"] == "engine_profile_not_regular",
        "{reply}"
    );
    assert!(fs::symlink_metadata(&profile).unwrap().is_symlink());
    assert_eq!(fs::read_to_string(&target).unwrap(), "port = 38002\n");
}
