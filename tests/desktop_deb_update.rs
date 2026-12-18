#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
//! Explicit offline acceptance against an already installed real old Desktop DEB and a
//! real newer release candidate. Nothing is installed, downloaded or launched by this test.
use ring::{
    digest,
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::Write,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn sha(b: &[u8]) -> String {
    hex(digest::digest(&digest::SHA256, b).as_ref())
}
fn key() -> Ed25519KeyPair {
    let private = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    Ed25519KeyPair::from_pkcs8(private.as_ref()).unwrap()
}
fn call(cli: &Path, cfg: &Path, file: Option<&Path>) -> Value {
    let action = if file.is_some() {
        "update-stage"
    } else {
        "update-check"
    };
    let mut child = Command::new(cli)
        .arg("--config")
        .arg(cfg)
        .args(["desktop", action])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(p) = file {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(json!({"path":p}).to_string().as_bytes())
            .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(out.status.success(), v["ok"].as_bool().unwrap(), "{v}");
    v
}
fn envelope(feed: &Path, k: &Ed25519KeyPair, doc: &Value) {
    let document = doc.to_string();
    fs::write(
        feed,
        json!({"signature":hex(k.sign(document.as_bytes()).as_ref()),"document":document})
            .to_string(),
    )
    .unwrap();
}
fn state(v: &Value, expected: &str) {
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["update_state"], expected, "{v}");
    assert_eq!(v["auto_install"], false);
}
fn denied(v: Value, reason: &str) {
    assert_eq!(v["ok"], false, "{v}");
    assert_eq!(v["error"], reason, "{v}");
}
fn canon(v: &str) -> String {
    format!("relay-rs-{v}-linux-amd64-desktop-preview.deb")
}
#[test]
#[ignore = "requires independently SHA-pinned real newer DEB and installed older desktop; see docs/preview-updates.md"]
fn installed_desktop_checks_and_stages_real_deb() {
    let cli = env::var_os("SLYNE_ACCEPT_CLI")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_relay-rs")));
    let source = PathBuf::from(env::var_os("SLYNE_ACCEPT_DEB").unwrap());
    let current = env::var("SLYNE_ACCEPT_INSTALLED_VERSION").unwrap();
    let offered = env::var("SLYNE_ACCEPT_DEB_VERSION").unwrap();
    let expected_sha = env::var("SLYNE_ACCEPT_DEB_SHA256").unwrap();
    let bytes = fs::read(&source).unwrap();
    assert_eq!(
        sha(&bytes),
        expected_sha,
        "restore the independently verified real candidate"
    );
    let tmp = tempfile::tempdir().unwrap();
    let cfg = tmp.path().join("relay.toml");
    fs::write(&cfg, "# unchanged\n").unwrap();
    let baseline = call(&cli, &cfg, None);
    state(&baseline, "not_configured");
    assert_eq!(baseline["current_version"], current);
    let feed = tmp.path().join("feed.json");
    let k = key();
    fs::write(
        tmp.path().join("update.toml"),
        format!(
            "manifest = {:?}\npublisher_public_key = {:?}\n",
            feed,
            hex(k.public_key().as_ref())
        ),
    )
    .unwrap();
    let doc = json!({"schema":2,"channel":"preview","target":"linux-amd64-desktop-deb",
        "debian_package":"relay-rs","version":offered,"installer_name":canon(&offered),
        "installer_size":bytes.len(),"installer_sha256":expected_sha});
    envelope(&feed, &k, &doc);
    let available = call(&cli, &cfg, None);
    state(&available, "available");
    assert_eq!(available["available_version"], offered);
    assert!(available["staged_installer"].is_null());
    let cache = tmp.path().join("verified-updates");
    assert!(!cache.exists(), "check does not pre-stage");
    // A user may save an authorized DEB under a descriptive name. SHA and package identity
    // pin bytes, while only the canonical signed basename can appear in our private cache.
    let good = tmp.path().join("download.deb");
    fs::write(&good, &bytes).unwrap();
    let r = call(&cli, &cfg, Some(&good));
    state(&r, "verified");
    let staged = cache.join(canon(&offered));
    assert_eq!(r["staged_installer"], staged.to_str().unwrap());
    assert_eq!(fs::read(&staged).unwrap(), bytes);
    assert_eq!(
        fs::metadata(&staged).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        fs::metadata(&cache).unwrap().permissions().mode() & 0o777,
        0o700
    );
    state(&call(&cli, &cfg, Some(&good)), "verified");
    let link = tmp.path().join("link.deb");
    symlink(&source, &link).unwrap();
    denied(call(&cli, &cfg, Some(&link)), "wrong_installer_file");
    let mut altered = bytes.clone();
    altered[8] ^= 1;
    fs::write(&good, &altered).unwrap();
    denied(call(&cli, &cfg, Some(&good)), "installer_hash_mismatch");
    fs::write(&good, &bytes).unwrap();
    fs::write(&staged, b"keep").unwrap();
    denied(call(&cli, &cfg, Some(&good)), "installer_size_mismatch");
    assert_eq!(fs::read(&staged).unwrap(), b"keep");
    fs::remove_file(&staged).unwrap();
    symlink(&source, &staged).unwrap();
    denied(call(&cli, &cfg, Some(&good)), "insecure_staged_installer");
    assert!(staged.is_symlink());
    fs::remove_file(&staged).unwrap();
    fs::set_permissions(&cache, fs::Permissions::from_mode(0o755)).unwrap();
    denied(call(&cli, &cfg, Some(&good)), "insecure_update_cache");
    assert!(!staged.exists());
    fs::set_permissions(&cache, fs::Permissions::from_mode(0o700)).unwrap();
    for (field, value, reason) in [
        ("channel", "stable", "wrong_update_package"),
        ("debian_package", "other", "wrong_update_package"),
        ("target", "windows-x64-msi", "wrong_update_package"),
        (
            "upgrade_code",
            "c68b50af-07d5-4cc9-938f-372def61e483",
            "wrong_update_package",
        ),
        (
            "installer_name",
            "../other.deb",
            "invalid_installer_filename",
        ),
    ] {
        let mut bad = doc.clone();
        bad[field] = json!(value);
        envelope(&feed, &k, &bad);
        denied(call(&cli, &cfg, None), reason);
    }
    let foreign = key();
    envelope(&feed, &foreign, &doc);
    denied(call(&cli, &cfg, None), "invalid_update_signature");
    envelope(&feed, &k, &doc);
    let mut old_frame: Value = serde_json::from_slice(&fs::read(&feed).unwrap()).unwrap();
    old_frame["document"] = json!(format!("{} ", old_frame["document"].as_str().unwrap()));
    fs::write(&feed, old_frame.to_string()).unwrap();
    denied(call(&cli, &cfg, None), "invalid_update_signature");
    // Real unchanged package bytes signed under a false newer version must not be staged.
    let mut false_ver = doc.clone();
    false_ver["version"] = json!("250.0.0");
    false_ver["installer_name"] = json!(canon("250.0.0"));
    envelope(&feed, &k, &false_ver);
    denied(call(&cli, &cfg, Some(&good)), "wrong_debian_package");
    assert!(!cache.join(canon("250.0.0")).exists());
    for (version, expected) in [(current.as_str(), "current"), ("0.0.0", "feed_is_older")] {
        let mut other = doc.clone();
        other["version"] = json!(version);
        other["installer_name"] = json!(canon(version));
        envelope(&feed, &k, &other);
        state(&call(&cli, &cfg, None), expected);
        denied(
            call(&cli, &cfg, Some(&good)),
            "installer_is_not_a_newer_version",
        );
    }
    assert_eq!(fs::read(&cfg).unwrap(), b"# unchanged\n");
    assert_eq!(sha(&fs::read(&source).unwrap()), expected_sha);
    assert_eq!(fs::read_dir(cache).unwrap().count(), 0);
    println!(
        "Installed {current} / real {offered}: {} bytes SHA-256 {expected_sha}; check, private stage, repeated verification and rejection paths passed. No installation.",
        bytes.len()
    );
}
