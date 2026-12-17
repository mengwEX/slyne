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
fn provider_allowance_is_independent_redacted_and_preserved_across_node_refresh() {
    let dir = tempdir().unwrap();
    let config = dir.path().join("relay.toml");
    let source = dir.path().join("source.json");
    let metadata = dir.path().join("private-provider-metadata.txt");
    fs::write(
        &source,
        r#"{"proxies":[{"name":"fixture","type":"socks5","server":"127.0.0.1","port":17891}]}"#,
    )
    .unwrap();
    for id in ["alpha", "beta"] {
        assert!(
            desktop(
                &config,
                "source-import",
                Some(json!({"source_id":id,"label":id,"source":source}))
            )
            .0
        );
    }
    let (_, empty) = desktop(&config, "sources", None);
    assert_eq!(empty["sources"][0]["allowance"]["state"], "unknown");
    assert!(empty["sources"][0]["allowance"]["observed_at_unix"].is_null());
    fs::write(&metadata,"Subscription-Userinfo: upload=1024; download=2048; total=8192; expire=2000000000; unused=secret-sentinel").unwrap();
    let (ok, recorded) = desktop(
        &config,
        "source-allowance",
        Some(json!({"source_id":"alpha","metadata_file":metadata})),
    );
    assert!(ok);
    let plan = &recorded["sources"][0]["allowance"];
    assert_eq!(plan["remaining_bytes"], 5120);
    assert_eq!(plan["expires_at_unix"], 2000000000);
    assert_eq!(plan["remaining_basis"], "calculated_from_reported_fields");
    assert!(plan["observed_at_unix"].as_u64().unwrap() > 0);
    assert_eq!(recorded["sources"][1]["allowance"]["state"], "unknown");
    let saved = fs::read_to_string(dir.path().join("relay.toml.sources.json")).unwrap();
    assert!(!saved.contains("secret-sentinel") && !saved.contains("private-provider-metadata"));
    assert!(!recorded.to_string().contains("secret-sentinel"));
    fs::write(&source, r#"{"proxies":[]}"#).unwrap();
    let (ok, refreshed) = desktop(
        &config,
        "source-import",
        Some(json!({"source_id":"alpha","label":"Alpha","source":source})),
    );
    assert!(ok);
    assert_eq!(refreshed["sources"][0]["allowance"], *plan);
    fs::write(
        &metadata,
        r#"{"remaining_bytes":55,"resets_at_unix":2000000001}"#,
    )
    .unwrap();
    let (ok, reported) = desktop(
        &config,
        "source-allowance",
        Some(json!({"source_id":"beta","metadata_file":metadata})),
    );
    assert!(ok);
    assert_eq!(reported["sources"][0]["allowance"], *plan);
    assert_eq!(reported["sources"][1]["allowance"]["remaining_bytes"], 55);
    assert_eq!(
        reported["sources"][1]["allowance"]["resets_at_unix"],
        2000000001u64
    );
    assert_eq!(
        reported["sources"][1]["allowance"]["remaining_basis"],
        "reported"
    );
    assert_eq!(reported["sources"][1]["allowance"]["state"], "partial");
    fs::write(&metadata, b"invalid metadata page secret-sentinel").unwrap();
    let (ok, invalid) = desktop(
        &config,
        "source-allowance",
        Some(json!({"source_id":"alpha","metadata_file":metadata})),
    );
    assert!(ok);
    assert_eq!(invalid["sources"][0]["allowance"]["state"], "unknown");
    assert!(invalid["sources"][0]["allowance"]["remaining_bytes"].is_null());
    assert_eq!(
        invalid["sources"][1]["allowance"],
        reported["sources"][1]["allowance"]
    );
    assert!(invalid["selection"].is_null());
}
