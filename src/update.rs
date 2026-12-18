//! Opt-in, signed manifest verification for the installed Windows desktop preview.
//! Downloads are opt-in, verified and never executed. No settings are edited.
#[path = "update_msi.rs"]
mod msi;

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
    // Optional public CA certificate for this operator-configured origin only.
    // This does not turn off TLS verification or change system trust.
    tls_ca_pem: Option<String>,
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

fn feed_url(source: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(source).map_err(|_| anyhow::anyhow!("invalid_update_feed"))?;
    ensure!(source.starts_with("https://") && !source.bytes().any(|b| b.is_ascii_control() || b == 92u8)
        && url.scheme() == "https" && url.host().is_some() && url.username().is_empty()
        && url.password().is_none() && url.query().is_none() && url.fragment().is_none()
        && !url.path().ends_with('/'), "invalid_update_feed");
    Ok(url)
}
fn http(trust: &Trust) -> Result<reqwest::blocking::Client> {
    let mut builder=reqwest::blocking::Client::builder().https_only(true).no_proxy()
        .connect_timeout(Duration::from_secs(8)).redirect(reqwest::redirect::Policy::none());
    if let Some(pem)=trust.tls_ca_pem.as_deref() {
        ensure!(pem.len()<=16384 && pem.trim().starts_with("-----BEGIN CERTIFICATE-----")
            && pem.trim().ends_with("-----END CERTIFICATE-----")
            && pem.matches("-----BEGIN CERTIFICATE-----").count()==1
            && !pem.contains("PRIVATE KEY"), "invalid_update_tls_ca");
        let cert=reqwest::Certificate::from_pem(pem.as_bytes()).map_err(|_|anyhow::anyhow!("invalid_update_tls_ca"))?;
        builder=builder.tls_built_in_root_certs(false).add_root_certificate(cert);
    }
    builder.build().map_err(|_|anyhow::anyhow!("update_feed_unavailable"))
}
fn get(client:&reqwest::blocking::Client, url:reqwest::Url, timeout:u64) ->Result<reqwest::blocking::Response> {
    let response=client.get(url).header(reqwest::header::ACCEPT_ENCODING,"identity")
        .timeout(Duration::from_secs(timeout)).send().map_err(|_|anyhow::anyhow!("update_feed_unavailable"))?;
    ensure!(response.status()==reqwest::StatusCode::OK
        && !response.headers().contains_key(reqwest::header::CONTENT_RANGE)
        && response.headers().get(reqwest::header::CONTENT_ENCODING).is_none_or(|v|v.as_bytes()==b"identity"),
        "update_feed_unavailable");
    Ok(response)
}
fn manifest(trust:&Trust) ->Result<(Vec<u8>,Option<(reqwest::blocking::Client,reqwest::Url)>)> {
    if trust.manifest.starts_with("https://") {
        let url=feed_url(&trust.manifest)?; let client=http(trust)?;
        let response=get(&client,url.clone(),10)?;
        Ok((read_metadata(response)?,Some((client,url))))
    } else {
        let path=Path::new(&trust.manifest);
        ensure!(local_path(path) && trust.tls_ca_pem.is_none(), "invalid_update_feed");
        Ok((read_metadata(File::open(path).map_err(|_|anyhow::anyhow!("update_feed_unavailable"))?)?,None))
    }
}
fn offer(trust:&Trust,key:&[u8;32],envelope:&[u8]) ->String {
    let mut h=digest::Context::new(&digest::SHA256);
    h.update(b"slyne-signed-download-v1"); h.update(key);
    for blob in [trust.manifest.as_bytes(),trust.tls_ca_pem.as_deref().unwrap_or("").as_bytes(),envelope] {
        h.update(&(blob.len() as u64).to_be_bytes()); h.update(blob);
    }
    h.finish().as_ref().iter().map(|b|format!("{b:02x}")).collect()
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

fn verified_copy(mut src: impl Read, mut dst: impl Write, expected: &Candidate) -> Result<()> {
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

fn not_link(m:&fs::Metadata)->bool {
    if m.file_type().is_symlink(){return false;}
    #[cfg(windows)] { use std::os::windows::fs::MetadataExt; if m.file_attributes() & 0x400 != 0 {return false;} }
    true
}
fn download(client:&reqwest::blocking::Client,url:&reqwest::Url,parent:&Path,c:&Candidate)->Result<PathBuf>{
    // Filename is canonical, ASCII and signed; no absolute or relative URL is accepted from the feed.
    let target=url.join(&c.file_name).map_err(|_|anyhow::anyhow!("invalid_installer_filename"))?;
    ensure!(target.origin()==url.origin(), "wrong_installer_origin");
    let response=get(client,target,120)?;
    ensure!(response.content_length().is_none_or(|n| n==c.size), "installer_size_mismatch");
    // Untrusted bytes live outside verified-updates. Temporary files are removed on every error.
    let mut file=tempfile::Builder::new().prefix(".slyne-download-").suffix(".msi").tempfile_in(parent)
        .map_err(|_|anyhow::anyhow!("installer_stage_failed"))?;
    verified_copy(response,&mut file,c)?;
    file.as_file().sync_all().map_err(|_|anyhow::anyhow!("installer_stage_failed"))?;
    // Windows Installer requires a path without an open writer. Re-open read-only
    // and prohibit writes while verifying the final bytes and publishing the name.
    let file=file.into_temp_path();
    let mut options=fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)] {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0x01 | 0x04); // FILE_SHARE_READ | FILE_SHARE_DELETE
    }
    let guard=options.open(&file).map_err(|_|anyhow::anyhow!("installer_stage_failed"))?;
    verified_copy(&guard,io::sink(),c)?;
    msi::inspect(&file,&c.version.to_string(),UPGRADE_CODE)?;
    let cache=parent.join("verified-updates");
    match fs::create_dir(&cache) {
        Ok(())=>(),
        Err(e) if e.kind()==io::ErrorKind::AlreadyExists => (),
        Err(_)=>bail!("installer_stage_failed"),
    }
    let m=fs::symlink_metadata(&cache).map_err(|_|anyhow::anyhow!("installer_stage_failed"))?;
    ensure!(not_link(&m) && m.is_dir(),"unsafe_installer_stage");
    let target=cache.join(&c.file_name);
    match file.persist_noclobber(&target) {
        Ok(_)=>(),
        Err(e) if e.error.kind()==io::ErrorKind::AlreadyExists => {
            let m=fs::symlink_metadata(&target).map_err(|_|anyhow::anyhow!("installer_stage_failed"))?;
            ensure!(not_link(&m) && m.is_file() && m.len()==c.size,"unsafe_installer_stage");
            let f=File::open(&target).map_err(|_|anyhow::anyhow!("installer_stage_failed"))?;
            verified_copy(f,io::sink(),c)?;
            msi::inspect(&target,&c.version.to_string(),UPGRADE_CODE)?;
        }
        Err(_)=>bail!("installer_stage_failed"),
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

#[cfg(test)]
fn run(config: &Path, selected: Option<&Path>, current: Version, supported: bool) -> Result<Value> {
    run_inner(config,selected,None,current,supported)
}
fn run_inner(config:&Path, selected:Option<&Path>, requested:Option<&str>, current:Version, supported:bool) ->Result<Value> {
    if let Some(id)=requested {ensure!(decode_hex::<32>(id).is_some(), "invalid_download_offer");}
    if !supported {
        return Ok(report("unsupported_install", current, None, None));
    }
    let parent = config.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let Some(trust) = trust(&parent.join("update.toml"))? else {
        return Ok(report("not_configured", current, None, None));
    };
    let key = decode_hex::<32>(&trust.publisher_public_key).context("invalid_update_public_key")?;
    let (bytes,remote) = manifest(&trust)?;
    let candidate = validate(&bytes, &key)?;
    if candidate.version <= current {
        ensure!(selected.is_none() && requested.is_none(), "installer_is_not_a_newer_version");
        let state = if candidate.version == current { "current" } else { "feed_is_older" };
        return Ok(report(state, current, Some(candidate.version), None));
    }
    let pinned=remote.as_ref().map(|_|offer(&trust,&key,&bytes));
    if let Some(id)=requested {
        let (client,url)=remote.as_ref().context("download_requires_trusted_https_feed")?;
        ensure!(pinned.as_deref()==Some(id), "download_offer_changed");
        let staged=download(client,url,parent,&candidate)?;
        let mut r=report("verified",current,Some(candidate.version),Some(staged));
        r["download_offer"]=json!(pinned);
        return Ok(r);
    }
    match selected {
        None => {
            let mut r=report("available",current,Some(candidate.version),None);
            r["download_offer"]=json!(pinned); Ok(r)
        },
        Some(path) => Ok(report("verified", current, Some(candidate.version),
            Some(stage(path, &parent.join("verified-updates"), &candidate)?))),
    }
}

pub fn execute(config: &Path, selected: Option<&Path>) -> Result<Value> {
    execute_mode(config,selected,None)
}
pub fn execute_download(config:&Path,requested:&str)->Result<Value> {
    execute_mode(config,None,Some(requested))
}
fn execute_mode(config:&Path,selected:Option<&Path>,requested:Option<&str>)->Result<Value> {
    // This source is the package version used by packaging CI, not the CLI's own version.
    let package: toml::Value = toml::from_str(include_str!("../desktop/Cargo.toml"))
        .context("invalid_desktop_package_version")?;
    let current = package.get("package").and_then(|p| p.get("version"))
        .and_then(toml::Value::as_str).and_then(Version::parse).context("invalid_desktop_package_version")?;
    run_inner(config, selected, requested, current, cfg!(all(windows, target_arch = "x86_64")))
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
