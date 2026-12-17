#![cfg(all(windows, target_arch = "x86_64"))]

// Explicit, offline acceptance against known local package files. This never installs anything.
use relay_rs::preview_manifest::encode_hex;
use ring::{
    digest,
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

fn fixture(name: &str) -> PathBuf {
    let path = PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("set {name}")));
    assert!(path.is_absolute() && path.is_file(), "invalid {name}");
    path
}

fn sha(path: &Path) -> String {
    encode_hex(digest::digest(&digest::SHA256, &fs::read(path).unwrap()).as_ref())
}

fn good(out: Output) {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
fn rejected(out: Output, reason: &str, output_file: &Path) {
    assert!(!out.status.success(), "expected: {reason}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(reason),
        "{out:?}"
    );
    assert!(!output_file.exists());
}

fn prepare(publisher: &Path, msi: &Path, hash: &str, after: &str, out: &Path) -> Output {
    Command::new(publisher)
        .args(["prepare", "--msi"])
        .arg(msi)
        .args(["--expected-sha256", hash, "--after", after, "--out"])
        .arg(out)
        .output()
        .unwrap()
}

fn seal(publisher: &Path, document: &Path, sig: &Path, key: &str, out: &Path) -> Output {
    Command::new(publisher)
        .args(["seal", "--document"])
        .arg(document)
        .arg("--signature")
        .arg(sig)
        .args(["--public-key", key, "--out"])
        .arg(out)
        .output()
        .unwrap()
}

fn call(consumer: &Path, config: &Path, action: &str, file: Option<&Path>) -> Value {
    let mut child = Command::new(consumer)
        .arg("--config")
        .arg(config)
        .args(["desktop", action])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(path) = file {
        let input = json!({"path":path}).to_string();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    let result = child.wait_with_output().unwrap();
    assert!(result.stderr.is_empty());
    let reply: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(reply["ok"], result.status.success());
    reply
}

fn publish_test_signature(
    publisher: &Path,
    document: &Path,
    raw_sig: &Path,
    key: &Ed25519KeyPair,
    out: &Path,
) {
    let bytes = fs::read(document).unwrap();
    assert_ne!(
        bytes.last(),
        Some(&b'\n'),
        "sign exact document without synthetic newline"
    );
    fs::write(raw_sig, key.sign(&bytes).as_ref()).unwrap();
    good(seal(
        publisher,
        document,
        raw_sig,
        &encode_hex(key.public_key().as_ref()),
        out,
    ));
    let envelope: Value = serde_json::from_slice(&fs::read(out).unwrap()).unwrap();
    assert_eq!(envelope["document"].as_str().unwrap().as_bytes(), bytes);
}

#[test]
#[ignore = "requires known, offline MSI fixtures and a real compatible Windows candidate companion"]
fn publisher_and_unmodified_consumer_round_trip() {
    let publisher = fixture("SLYNE_TEST_PUBLISHER");
    let consumer = fixture("SLYNE_TEST_PREVIEW_CONSUMER");
    let real = fixture("SLYNE_TEST_VERIFIED_PREVIEW_MSI");
    let real_hash = std::env::var("SLYNE_TEST_VERIFIED_PREVIEW_SHA256").unwrap();
    let next = fixture("SLYNE_TEST_INERT_NEXT_MSI");
    let wrong = fixture("SLYNE_TEST_INERT_X86_MSI");
    let stable = fixture("SLYNE_TEST_INERT_STABLE_MSI");
    let lab = tempfile::tempdir().unwrap();
    let dir = lab.path();
    let document = dir.join("real-document.json");
    let no_file = dir.join("must-not-exist.json");
    let profile = dir.join("relay.toml");
    let profile_bytes = b"port = 20041\n";
    fs::write(&profile, profile_bytes).unwrap();

    // Known 0.2.2 bytes and hostname/network independent input. Reproducible signing payload.
    good(prepare(&publisher, &real, &real_hash, "0.2.1", &document));
    let before = fs::read(&document).unwrap();
    let repeat = dir.join("repeat.json");
    good(prepare(
        &publisher,
        &real,
        &real_hash.to_uppercase(),
        "0.2.1",
        &repeat,
    ));
    assert_eq!(fs::read(&repeat).unwrap(), before);
    let failed = prepare(&publisher, &real, &real_hash, "0.2.1", &document);
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("output_already_exists"));
    assert_eq!(fs::read(&document).unwrap(), before);
    let data: Value = serde_json::from_slice(&before).unwrap();
    assert_eq!(data["version"], "0.2.2");
    assert_eq!(data["target"], "windows-x64-msi");
    assert_eq!(data["channel"], "preview");
    assert_eq!(data["installer_sha256"], real_hash.to_lowercase());
    assert_eq!(data["installer_size"], fs::metadata(&real).unwrap().len());
    assert_eq!(
        data["installer_name"],
        "relay-rs-0.2.2-windows-x64-desktop-preview.msi"
    );
    assert_eq!(sha(&real), real_hash.to_lowercase());

    rejected(
        prepare(&publisher, &real, &real_hash, "0.2.2", &no_file),
        "installer_is_not_a_newer_version",
        &no_file,
    );
    rejected(
        prepare(&publisher, &real, &"99".repeat(32), "0.2.1", &no_file),
        "installer_hash_mismatch",
        &no_file,
    );
    rejected(
        prepare(&publisher, &stable, &sha(&stable), "0.2.2", &no_file),
        "wrong_preview_upgrade_code",
        &no_file,
    );
    rejected(
        prepare(&publisher, &wrong, &sha(&wrong), "0.2.2", &no_file),
        "wrong_msi_architecture",
        &no_file,
    );
    let wrong_name = dir.join("relay-rs-9.9.9-windows-x64-desktop-preview.msi");
    fs::copy(&real, &wrong_name).unwrap();
    rejected(
        prepare(&publisher, &wrong_name, &real_hash, "0.2.1", &no_file),
        "invalid_installer_filename",
        &no_file,
    );

    let private = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let key = Ed25519KeyPair::from_pkcs8(private.as_ref()).unwrap();
    let public = encode_hex(key.public_key().as_ref());
    let raw_sig = dir.join("signature.bin");
    let feed = dir.join("feed.json");
    publish_test_signature(&publisher, &document, &raw_sig, &key, &feed);
    let mut trust = toml::Table::new();
    trust.insert("manifest".into(), feed.to_str().unwrap().into());
    trust.insert("publisher_public_key".into(), public.clone().into());
    fs::write(dir.join("update.toml"), toml::to_string(&trust).unwrap()).unwrap();
    let actual = call(&consumer, &profile, "update-check", None);
    assert_eq!(actual["update_state"], "current");
    assert_eq!(actual["current_version"], "0.2.2");
    assert_eq!(actual["auto_install"], false);
    assert!(!dir.join("verified-updates").exists());

    // A separate inert future candidate (no runnable executables); tests just the update workflow.
    let next_document = dir.join("next-document.json");
    let next_feed = dir.join("next-feed.json");
    let next_hash = sha(&next);
    good(prepare(
        &publisher,
        &next,
        &next_hash,
        "0.2.2",
        &next_document,
    ));
    publish_test_signature(&publisher, &next_document, &raw_sig, &key, &next_feed);
    rejected(
        seal(
            &publisher,
            &next_document,
            &raw_sig,
            &"04".repeat(32),
            &no_file,
        ),
        "invalid_update_signature",
        &no_file,
    );
    let tampered_doc = dir.join("edited-after-signing.json");
    fs::write(
        &tampered_doc,
        [fs::read(&next_document).unwrap().as_slice(), b" "].concat(),
    )
    .unwrap();
    rejected(
        seal(&publisher, &tampered_doc, &raw_sig, &public, &no_file),
        "invalid_update_signature",
        &no_file,
    );
    fs::copy(&next_feed, &feed).unwrap();
    let check = call(&consumer, &profile, "update-check", None);
    assert_eq!(check["update_state"], "available");
    assert_eq!(check["available_version"], "0.2.3");
    assert!(!dir.join("verified-updates").exists());

    let changed_dir = dir.join("modified-msi");
    fs::create_dir(&changed_dir).unwrap();
    let change_path = changed_dir.join(next.file_name().unwrap());
    let mut changed = fs::read(&next).unwrap();
    let i = changed.len() - 1;
    changed[i] ^= 1;
    fs::write(&change_path, &changed).unwrap();
    rejected(
        prepare(&publisher, &change_path, &next_hash, "0.2.2", &no_file),
        "installer_hash_mismatch",
        &no_file,
    );
    let rejected_stage = call(&consumer, &profile, "update-stage", Some(&change_path));
    assert_eq!(rejected_stage["error"], "installer_hash_mismatch");
    let stage = call(&consumer, &profile, "update-stage", Some(&next));
    assert_eq!(stage["update_state"], "verified");
    assert_eq!(stage["auto_install"], false);
    let staged = Path::new(stage["staged_installer"].as_str().unwrap());
    assert!(staged.starts_with(dir.join("verified-updates")));
    assert_eq!(fs::read(staged).unwrap(), fs::read(&next).unwrap());
    assert_eq!(
        call(&consumer, &profile, "update-stage", Some(&next)),
        stage
    );
    assert_eq!(
        call(&consumer, &profile, "update-stage", Some(&change_path))["error"],
        "installer_hash_mismatch"
    );
    assert_eq!(sha(staged), next_hash);
    assert_eq!(fs::read(&profile).unwrap(), profile_bytes);
    assert!(
        !fs::read_dir(dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with(".slyne-msi-"))
    );
}
