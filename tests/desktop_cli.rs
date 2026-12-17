use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

use serde_json::{Value, json};
use tempfile::tempdir;

fn desktop(config: &Path, action: &str, input: Option<Value>) -> (bool, Value) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_relay-rs"))
        .arg("--config")
        .arg(config)
        .args(["desktop", action])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(input) = input {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.to_string().as_bytes())
            .unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.stderr.is_empty());
    (
        output.status.success(),
        serde_json::from_slice(&output.stdout).unwrap(),
    )
}

#[test]
fn import_and_select_round_trip_without_starting_proxy() {
    let dir = tempdir().unwrap();
    let config = dir.path().join("relay.toml");
    let subs = dir.path().join("fixture.yaml");
    let app = dir.path().join("App Example.exe");
    fs::write(&config, "port = 20031\n").unwrap();
    fs::write(&subs, "proxies:\n  - {name: fixture, type: http, server: 127.0.0.1, port: 20032, password: synthetic-secret}\n").unwrap();
    fs::write(&app, "inventory fixture only").unwrap();
    let (ok, out) = desktop(&config, "import", Some(json!({"source":subs})));
    assert!(ok, "{out}");
    assert_eq!(out["nodes"], 1);
    assert!(!out.to_string().contains("synthetic-secret"));
    let (ok, out) = desktop(&config, "select", Some(json!({"path":app,"enabled":true})));
    assert!(ok, "{out}");
    let (_, out) = desktop(&config, "apps", None);
    assert!(
        out["apps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["name"] == "App Example.exe" && a["selected"] == true)
    );
    let cfg: toml::Value = fs::read_to_string(&config).unwrap().parse().unwrap();
    assert_eq!(cfg["port"].as_integer(), Some(20031));
    let (_, status) = desktop(&config, "status", None);
    assert_eq!(status["subscription_configured"], true);
    assert_eq!(status["running"], false);
    fs::remove_file(&app).unwrap();
    let (ok, out) = desktop(&config, "select", Some(json!({"path":app,"enabled":false})));
    assert!(ok, "{out}");
}

#[test]
fn invalid_subscription_does_not_replace_current_settings() {
    let dir = tempdir().unwrap();
    let config = dir.path().join("relay.toml");
    let file = dir.path().join("invalid.yaml");
    fs::write(&file, "invalid-secret").unwrap();
    let saved = "port = 20032\n";
    fs::write(&config, saved).unwrap();
    let (ok, out) = desktop(&config, "import", Some(json!({"source":file})));
    assert!(!ok);
    assert!(!out.to_string().contains("invalid-secret"));
    assert_eq!(fs::read_to_string(&config).unwrap(), saved);
}


#[test]
fn update_check_defaults_to_no_feed_or_network() {
    let dir = tempdir().unwrap();
    let config = dir.path().join("relay.toml");
    let input = b"port = 20042\n";
    fs::write(&config,input).unwrap();
    let (ok, out) = desktop(&config,"update-check",None);
    assert!(ok);
    assert_eq!(out["ok"], true);
    assert_eq!(out["auto_install"], false);
    assert_eq!(out["update_state"], if cfg!(all(windows,target_arch="x86_64")) {
        "not_configured"
    } else {
        "unsupported_install"
    });
    assert_eq!(fs::read(config).unwrap(),input);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(),1);
}
