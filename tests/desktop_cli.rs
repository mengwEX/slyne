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
    let package: toml::Value = toml::from_str(include_str!("../desktop/Cargo.toml")).unwrap();
    assert_eq!(out["current_version"], package["package"]["version"].as_str().unwrap());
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
    let package = dir.path().join("relay-rs-0.2.3-windows-x64-desktop-preview.msi");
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
        "upgrade_code":"c68b50af-07d5-4cc9-938f-372def61e483","version":"0.2.3",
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
    assert_eq!(update["available_version"],"0.2.3");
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

#[test]
fn explicit_provider_refresh_rejects_insecure_inputs_and_missing_source_without_a_network_call() {
    let tmp=tempdir().unwrap();
    let cfg=tmp.path().join("relay.toml");
    let (ok,view)=desktop(&cfg,"sources",None);
    assert!(ok);assert_eq!(view["source_capabilities"],json!({"https_import":true,"https_refresh":true,"address_stored":false}));
    // The reserved documentation domain should never be contacted for a missing source.
    for (id,url,expected) in [
        ("dev","http://sub.example.test/feed?token=secret-sentinel","source_requires_https"),
        ("dev","https://sub.example.test/feed?token=secret-sentinel","source_not_found"),
        ("invalid id","https://sub.example.test/feed?token=secret-sentinel","invalid_public_source_identity"),
    ]{
        let(ok,view)=desktop(&cfg,"source-refresh",Some(json!({"source_id":id,"source":url})));
        assert!(!ok);assert_eq!(view["error"],expected);assert!(!view.to_string().contains("secret-sentinel"));
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(),0);
    }
    let(ok,view)=desktop(&cfg,"source-import",Some(json!({"source_id":"dev","label":"Dev","source":"https://user:secret-sentinel@sub.example.test/"})));
    assert!(!ok);assert_eq!(view["error"],"source_requires_https_without_userinfo_or_fragment");
    assert!(!view.to_string().contains("secret-sentinel"));
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(),0);
}


#[cfg(windows)]
#[test]
fn running_app_inspection_is_read_only_and_instance_scoped() {
    use std::process::Child;
    use std::{thread, time::{Duration, Instant}};

    // Copies of the CLI with the same basename wait for JSON on stdin. Neither is
    // a proxy, nor does either enumerate other apps or open a socket.
    struct Waiting(Child);
    impl Waiting {
        fn new(exe: &Path, config: &Path) -> Self {
            Self(Command::new(exe).arg("--config").arg(config)
                .args(["desktop", "app-inspect"])
                .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null())
                .spawn().unwrap())
        }
        fn finish(&mut self) {
            self.0.stdin.take();
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                match self.0.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
                    _ => { let _ = self.0.kill(); let _ = self.0.wait(); break; }
                }
            }
        }
    }
    impl Drop for Waiting { fn drop(&mut self) { self.finish(); } }
    let root = tempdir().unwrap();
    let cfg = root.path().join("lab.toml");
    let base = Path::new(env!("CARGO_BIN_EXE_relay-rs"));
    let a = root.path().join("selected").join("fixture.exe");
    let b = root.path().join("sibling").join("fixture.exe");
    for p in [&a, &b] {
        fs::create_dir(p.parent().unwrap()).unwrap();
        fs::copy(base, p).unwrap();
    }
    // Start BOTH fixtures before selecting one, just as a user would.
    let mut first = Waiting::new(&a, &cfg);
    let other = Waiting::new(&b, &cfg);
    let pid = first.0.id();
    let other_pid = other.0.id();
    let (ok, response) = desktop(&cfg, "select", Some(json!({"path":a, "enabled":true})));
    assert!(ok, "{response}");
    assert_eq!(response["applied_live"], false);
    let before = fs::read(&cfg).unwrap();
    let read = |p: &Path, pid: u32, expected: Option<&str>| {
        let (ok, val) = desktop(&cfg, "app-inspect",
            Some(json!({"path":p, "pid":pid, "instance_token":expected})));
        assert!(ok, "{val}");
        assert_eq!(val["applied_live"], false);
        assert_eq!(val["flow_observed"], false);
        assert_eq!(val["backend"], "unavailable");
        // No proof here includes the raw image path or the sibling's identity.
        assert!(!val.as_object().unwrap().contains_key("path"));
        val
    };
    let seen = read(&a, pid, None);
    assert_eq!(seen["observation"], "observed_exact_image");
    let token = seen["instance_token"].as_str().unwrap();
    assert_eq!(token.len(), 16);
    assert_eq!(read(&a, pid, Some(token)), seen);
    let stale = if token == "0000000000000000" { "0000000000000001" } else { "0000000000000000" };
    let stale_reply = read(&a, pid, Some(stale));
    assert_eq!(stale_reply["observation"], "stale_instance");
    assert!(stale_reply["instance_token"].is_null());
    let mismatch = read(&a, other_pid, None);
    assert_eq!(mismatch["observation"], "path_mismatch");
    assert!(mismatch["instance_token"].is_null());
    assert_eq!(read(&b, other_pid, None)["observation"], "not_selected_exactly");
    let case_only = a.with_file_name("FIXTURE.EXE");
    assert_eq!(read(&case_only, pid, None)["observation"], "not_selected_exactly");
    let (ok, bad) = desktop(&cfg, "app-inspect",
        Some(json!({"path":a, "pid":pid, "instance_token":42})));
    assert!(!ok && bad["ok"] == false);
    first.finish(); // Keep our own Child's process handle open until after reinspection.
    let after = read(&a, pid, Some(token));
    assert!(matches!(after["observation"].as_str(), Some("process_exited" | "process_unavailable")));
    assert!(after["instance_token"].is_null());
    assert_eq!(fs::read(&cfg).unwrap(), before);
}
