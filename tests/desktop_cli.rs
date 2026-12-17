use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

use serde_json::{Value, json};
use tempfile::tempdir;

fn desktop(config: &Path, action: &str, input: Option<Value>) -> (bool, Value) {
    invoke_companion(Path::new(env!("CARGO_BIN_EXE_relay-rs")), config, action, input)
}

fn invoke_companion(exe: &Path, config: &Path, action: &str, input: Option<Value>) -> (bool, Value) {
    let mut child = Command::new(exe)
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


#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn signed_private_update_round_trips_via_companion_cli() {
    use ring::{digest, signature::{Ed25519KeyPair, KeyPair}};
    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
    let dir = tempdir().unwrap();
    let config = dir.path().join("relay.toml");
    let manifest = dir.path().join("manifest.json");
    let package = dir.path().join("relay-rs-0.2.2-windows-x64-desktop-preview.msi");
    let fixture = std::env::var_os("RELAY_TEST_NEXT_PREVIEW_MSI");
    let installed = std::env::var_os("RELAY_TEST_INSTALLED_PREVIEW_CLI");
    assert_eq!(fixture.is_some(), installed.is_some(), "pass both CI fixture paths");
    let exe = installed.as_deref().map(Path::new)
        .unwrap_or_else(|| Path::new(env!("CARGO_BIN_EXE_relay-rs")));
    let bytes = match fixture {
        Some(path) => {
            let payload = fs::read(path).unwrap();
            assert!(payload.starts_with(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]));
            payload
        }
        None => b"non-executable ABI test fixture".to_vec(),
    };
    fs::write(&package, &bytes).unwrap();
    let desktop = |config: &Path, action: &str, input| invoke_companion(exe, config, action, input);
    let key = Ed25519KeyPair::from_seed_unchecked(&[8u8; 32]).unwrap();
    let document = json!({
        "schema":1,"channel":"preview","target":"windows-x64-msi",
        "upgrade_code":"c68b50af-07d5-4cc9-938f-372def61e483","version":"0.2.2",
        "installer_name":package.file_name().unwrap().to_str().unwrap(),
        "installer_sha256":hex(digest::digest(&digest::SHA256, &bytes).as_ref()),
        "installer_size":bytes.len(),
    }).to_string();
    let signature = hex(key.sign(document.as_bytes()).as_ref());
    fs::write(&manifest, json!({"document":document, "signature":signature}).to_string()).unwrap();
    let mut trust = toml::Table::new();
    trust.insert("manifest".into(), toml::Value::String(manifest.display().to_string()));
    trust.insert("publisher_public_key".into(), toml::Value::String(hex(key.public_key().as_ref())));
    fs::write(dir.path().join("update.toml"), toml::to_string(&trust).unwrap()).unwrap();

    let (ok, update) = desktop(&config, "update-check", None);
    assert!(ok);
    assert_eq!(update["update_state"],"available");
    assert_eq!(update["available_version"],"0.2.2");
    assert!(!dir.path().join("verified-updates").exists());
    let (ok, staged) = desktop(&config,"update-stage",Some(json!({"path":package})));
    assert!(ok);
    assert_eq!(staged["update_state"],"verified");
    assert_eq!(staged["auto_install"],false);
    assert_eq!(fs::read(staged["staged_installer"].as_str().unwrap()).unwrap(),bytes);
    assert!(!config.exists());
    let mut changed = bytes.to_vec();
    changed[0] ^= 1;
    fs::write(&package,changed).unwrap();
    let (ok, rejected) = desktop(&config,"update-stage",Some(json!({"path":package})));
    assert!(!ok);
    assert_eq!(rejected["error"],"installer_hash_mismatch");
    assert_eq!(fs::read(staged["staged_installer"].as_str().unwrap()).unwrap(),bytes);
}
