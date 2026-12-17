//! Opt-in, signed manifest verification for the installed Windows desktop preview.
//! The updater never spawns an installer, downloads an installer, or edits settings.

use anyhow::{Context, Result, bail, ensure};
use ring::{digest, signature};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

const MAX_META: u64 = 64 * 1024;
const MAX_INSTALLER: u64 = 128 * 1024 * 1024;
const CHANNEL: &str = "preview";
const UPGRADE_CODE: &str = "c68b50af-07d5-4cc9-938f-372def61e483";
const TARGET: &str = "windows-x64-msi";

#[derive(Debug, Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Version(u8, u8, u16);
impl Version {
    fn parse(s: &str) -> Option<Self> {
        fn piece<T: std::str::FromStr>(part: &str) -> Option<T> {
            if part.is_empty() || (part.len() > 1 && part.starts_with('0'))
                || !part.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            part.parse().ok()
        }
        let mut p = s.split('.');
        let result = Self(piece(p.next()?)?, piece(p.next()?)?, piece(p.next()?)?);
        p.next().is_none().then_some(result)
    }
}
impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trust {
    manifest: String,
    publisher_public_key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    // The signature is over exactly the UTF-8 bytes of 'document'.
    document: String,
    signature: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u32,
    channel: String,
    upgrade_code: String,
    target: String,
    version: String,
    installer_name: String,
    installer_sha256: String,
    installer_size: u64,
}

#[derive(Debug)]
struct Candidate {
    version: Version,
    file_name: String,
    hash: [u8; 32],
    size: u64,
}

fn decode_hex<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != 2 * N || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; N];
    for (i, result) in out.iter_mut().enumerate() {
        *result = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn read_metadata(reader: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(MAX_META + 1).read_to_end(&mut bytes)
        .map_err(|_| anyhow::anyhow!("update_metadata_read_failed"))?;
    ensure!(bytes.len() as u64 <= MAX_META, "update_metadata_too_large");
    Ok(bytes)
}

fn trust(path: &Path) -> Result<Option<Trust>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => bail!("update_settings_unreadable"),
    };
    let bytes = read_metadata(file)?;
    let data = std::str::from_utf8(&bytes).map_err(|_| anyhow::anyhow!("invalid_update_settings"))?;
    Ok(Some(toml::from_str(data).map_err(|_| anyhow::anyhow!("invalid_update_settings"))?))
}

fn local_path(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        matches!(path.components().next(),
            Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    }
    #[cfg(not(windows))]
    {
        true
    }
}

fn manifest(source: &str) -> Result<Vec<u8>> {
    if source.starts_with("https://") {
        let url = reqwest::Url::parse(source).map_err(|_| anyhow::anyhow!("invalid_update_feed"))?;
        ensure!(url.scheme() == "https" && url.host().is_some() && url.username().is_empty()
            && url.password().is_none() && url.query().is_none() && url.fragment().is_none(),
            "invalid_update_feed");
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(10))
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build().map_err(|_| anyhow::anyhow!("update_feed_unavailable"))?;
        let response = client.get(url).send().map_err(|_| anyhow::anyhow!("update_feed_unavailable"))?;
        ensure!(response.status().is_success(), "update_feed_unavailable");
        read_metadata(response)
    } else {
        let path = Path::new(source);
        ensure!(local_path(path), "invalid_update_feed");
        read_metadata(File::open(path).map_err(|_| anyhow::anyhow!("update_feed_unavailable"))?)
    }
}

fn validate(bytes: &[u8], public_key: &[u8; 32]) -> Result<Candidate> {
    ensure!(bytes.len() as u64 <= MAX_META, "update_metadata_too_large");
    let frame: Envelope = serde_json::from_slice(bytes)
        .map_err(|_| anyhow::anyhow!("invalid_update_manifest"))?;
    let sig = decode_hex::<64>(&frame.signature).context("invalid_update_signature")?;
    // Parse fields only after cryptographic authentication.
    signature::UnparsedPublicKey::new(&signature::ED25519, public_key)
        .verify(frame.document.as_bytes(), &sig)
        .map_err(|_| anyhow::anyhow!("invalid_update_signature"))?;
    let data: Document = serde_json::from_str(&frame.document)
        .map_err(|_| anyhow::anyhow!("invalid_update_manifest"))?;
    ensure!(data.schema == 1 && data.channel == CHANNEL
        && data.upgrade_code.eq_ignore_ascii_case(UPGRADE_CODE)
        && data.target == TARGET, "wrong_update_package");
    let version = Version::parse(&data.version).context("invalid_update_version")?;
    ensure!(data.installer_name == format!("relay-rs-{version}-windows-x64-desktop-preview.msi"),
        "invalid_installer_filename");
    ensure!((1..=MAX_INSTALLER).contains(&data.installer_size), "invalid_installer_size");
    Ok(Candidate {
        version,
        file_name: data.installer_name,
        hash: decode_hex::<32>(&data.installer_sha256).context("invalid_installer_hash")?,
        size: data.installer_size,
    })
}

fn verified_copy(mut src: File, mut dst: impl Write, expected: &Candidate) -> Result<()> {
    let mut checksum = digest::Context::new(&digest::SHA256);
    let mut chunk = [0_u8; 32 * 1024];
    let mut remaining = expected.size;
    while remaining > 0 {
        let bound = chunk.len().min(remaining as usize);
        let n = src.read(&mut chunk[..bound])
            .map_err(|_| anyhow::anyhow!("installer_read_failed"))?;
        ensure!(n > 0, "installer_size_mismatch");
        checksum.update(&chunk[..n]);
        dst.write_all(&chunk[..n]).map_err(|_| anyhow::anyhow!("installer_stage_failed"))?;
        remaining -= n as u64;
    }
    ensure!(src.read(&mut chunk[..1]).map_err(|_| anyhow::anyhow!("installer_read_failed"))? == 0,
        "installer_size_mismatch");
    ensure!(checksum.finish().as_ref() == expected.hash.as_slice(), "installer_hash_mismatch");
    Ok(())
}

fn stage(source: &Path, cache: &Path, candidate: &Candidate) -> Result<PathBuf> {
    ensure!(local_path(source) && source.file_name().and_then(|n| n.to_str())
        == Some(candidate.file_name.as_str()), "wrong_installer_file");
    let src = File::open(source).map_err(|_| anyhow::anyhow!("installer_read_failed"))?;
    let info = src.metadata().map_err(|_| anyhow::anyhow!("installer_read_failed"))?;
    ensure!(info.is_file() && info.len() == candidate.size, "installer_size_mismatch");
    fs::create_dir_all(cache).map_err(|_| anyhow::anyhow!("installer_stage_failed"))?;
    let target = cache.join(&candidate.file_name);
    let mut staged = tempfile::NamedTempFile::new_in(cache)
        .map_err(|_| anyhow::anyhow!("installer_stage_failed"))?;
    // Copy and verify the same bytes before atomic publish; never execute them.
    verified_copy(src, &mut staged, candidate)?;
    staged.as_file().sync_all().map_err(|_| anyhow::anyhow!("installer_stage_failed"))?;
    match staged.persist_noclobber(&target) {
        Ok(_) => (),
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {
            let present = File::open(&target).map_err(|_| anyhow::anyhow!("installer_stage_failed"))?;
            verified_copy(present, io::sink(), candidate)?;
        }
        Err(_) => bail!("installer_stage_failed"),
    }
    Ok(target)
}

fn report(state: &str, current: Version, available: Option<Version>, staged: Option<PathBuf>) -> Value {
    json!({
        "schema": 1, "ok": true, "update_state": state,
        "current_version": current.to_string(),
        "available_version": available.map(|v| v.to_string()),
        "staged_installer": staged.map(|p| p.display().to_string()),
        "auto_install": false,
    })
}

fn run(config: &Path, selected: Option<&Path>, current: Version, supported: bool) -> Result<Value> {
    if !supported {
        return Ok(report("unsupported_install", current, None, None));
    }
    let parent = config.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let Some(trust) = trust(&parent.join("update.toml"))? else {
        return Ok(report("not_configured", current, None, None));
    };
    let key = decode_hex::<32>(&trust.publisher_public_key).context("invalid_update_public_key")?;
    let bytes = manifest(&trust.manifest)?;
    let candidate = validate(&bytes, &key)?;
    if candidate.version <= current {
        ensure!(selected.is_none(), "installer_is_not_a_newer_version");
        let state = if candidate.version == current { "current" } else { "feed_is_older" };
        return Ok(report(state, current, Some(candidate.version), None));
    }
    match selected {
        None => Ok(report("available", current, Some(candidate.version), None)),
        Some(path) => Ok(report("verified", current, Some(candidate.version),
            Some(stage(path, &parent.join("verified-updates"), &candidate)?))),
    }
}

pub fn execute(config: &Path, selected: Option<&Path>) -> Result<Value> {
    // This source is the package version used by packaging CI, not the CLI's own version.
    let package: toml::Value = toml::from_str(include_str!("../desktop/Cargo.toml"))
        .context("invalid_desktop_package_version")?;
    let current = package.get("package").and_then(|p| p.get("version"))
        .and_then(toml::Value::as_str).and_then(Version::parse).context("invalid_desktop_package_version")?;
    run(config, selected, current, cfg!(all(windows, target_arch = "x86_64")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }
    fn key() -> Ed25519KeyPair {
        // Test-only seed. No key or default feed is shipped to users.
        Ed25519KeyPair::from_seed_unchecked(&[11u8; 32]).unwrap()
    }
    fn doc(version: &str, file: &[u8]) -> Value {
        json!({
            "schema":1,"channel":CHANNEL,"upgrade_code":UPGRADE_CODE,"target":TARGET,
            "version":version,"installer_name":format!("relay-rs-{version}-windows-x64-desktop-preview.msi"),
            "installer_size":file.len(),
            "installer_sha256":hex(digest::digest(&digest::SHA256, file).as_ref()),
        })
    }
    fn envelope(doc: Value, key: &Ed25519KeyPair) -> Vec<u8> {
        let document=doc.to_string();
        let sig=hex(key.sign(document.as_bytes()).as_ref());
        serde_json::to_vec(&json!({"document":document,"signature":sig})).unwrap()
    }

    #[test]
    fn version_comparison_is_strict_and_not_lexicographic() {
        assert!(Version::parse("0.2.10") > Version::parse("0.2.9"));
        for bad in ["0.02.1", "v0.2.1", "0.2", "0.2.1-beta", "256.0.1", "0.2.65536", "0.2.+1"] {
            assert!(Version::parse(bad).is_none());
        }
    }

    #[test]
    fn trusted_metadata_rejects_wrong_key_tamper_wrong_identity_and_name() {
        let key=key();
        let public_key: [u8;32]=key.public_key().as_ref().try_into().unwrap();
        let original=doc("0.2.2",b"fixture");
        let signed=envelope(original.clone(), &key);
        assert_eq!(validate(&signed,&public_key).unwrap().version,Version(0,2,2));
        assert!(validate(&signed,&[1u8;32]).is_err());
        let mut bad_frame: Value=serde_json::from_slice(&signed).unwrap();
        bad_frame["document"]=Value::String(bad_frame["document"].as_str().unwrap().replace("0.2.2","0.2.3"));
        assert!(validate(&serde_json::to_vec(&bad_frame).unwrap(), &public_key).is_err());
        let mut package=original.clone();
        package["upgrade_code"]=json!("badscope");
        assert!(validate(&envelope(package, &key), &public_key).is_err());
        let mut name=original;
        name["installer_name"]=json!("../../escape.msi");
        assert!(validate(&envelope(name,&key), &public_key).is_err());
    }

    #[test]
    fn offline_source_and_exact_staging_never_overwrite_or_touch_settings() {
        let d=tempfile::tempdir().unwrap();
        let config=d.path().join("relay.toml");
        let before=b"port = 20022\n";
        fs::write(&config,before).unwrap();
        let current=Version(0,2,1);
        assert_eq!(run(&config,None,current,true).unwrap()["update_state"],"not_configured");
        assert_eq!(run(&config,None,current,false).unwrap()["update_state"],"unsupported_install");
        let k=key();
        let feed=d.path().join("signed.json");
        let mut settings=toml::Table::new();
        settings.insert("manifest".into(),toml::Value::String(feed.display().to_string()));
        settings.insert("publisher_public_key".into(),toml::Value::String(hex(k.public_key().as_ref())));
        fs::write(d.path().join("update.toml"),toml::to_string(&settings).unwrap()).unwrap();
        let payload=b"fixture-only-not-a-real-msi";
        for (version, result) in [("0.2.0","feed_is_older"),("0.2.1","current"),("0.2.2","available")] {
            fs::write(&feed,envelope(doc(version,payload),&k)).unwrap();
            assert_eq!(run(&config,None,current,true).unwrap()["update_state"],result);
        }
        let installer=d.path().join("relay-rs-0.2.2-windows-x64-desktop-preview.msi");
        fs::write(&installer,payload).unwrap();
        assert_eq!(run(&config,Some(&installer),current,true).unwrap()["update_state"],"verified");
        let staged=d.path().join("verified-updates").join(installer.file_name().unwrap());
        assert_eq!(fs::read(&staged).unwrap(),payload);
        assert_eq!(run(&config,Some(&installer),current,true).unwrap()["update_state"],"verified");
        fs::write(&staged,b"no overwrite").unwrap();
        assert!(run(&config,Some(&installer),current,true).is_err());
        assert_eq!(fs::read(&staged).unwrap(),b"no overwrite");
        let mut edited=payload.to_vec();
        edited[0]^=1;
        fs::write(&installer,edited).unwrap();
        assert!(run(&config,Some(&installer),current,true).is_err());
        assert_eq!(fs::read(&config).unwrap(),before);
    }
}
