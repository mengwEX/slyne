//! Wire format shared by the offline publisher and the consumer-side updater.

use anyhow::{Context, Result, ensure};
use ring::signature;
use serde::{Deserialize, Serialize};

pub const MAX_META: u64 = 64 * 1024;
pub const MAX_INSTALLER: u64 = 128 * 1024 * 1024;
pub const CHANNEL: &str = "preview";
pub const UPGRADE_CODE: &str = "c68b50af-07d5-4cc9-938f-372def61e483";
pub const TARGET: &str = "windows-x64-msi";

#[derive(Debug, Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub struct Version(pub u8, pub u8, pub u16);
impl Version {
    pub fn parse(s: &str) -> Option<Self> {
        fn piece<T: std::str::FromStr>(part: &str) -> Option<T> {
            if part.is_empty()
                || (part.len() > 1 && part.starts_with('0'))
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

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    // The signature is over exactly the UTF-8 bytes of 'document'.
    document: String,
    signature: String,
}

#[derive(Deserialize, Serialize)]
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
pub struct Candidate {
    pub version: Version,
    pub file_name: String,
    pub hash: [u8; 32],
    pub size: u64,
}

pub fn decode_hex<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != 2 * N || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; N];
    for (i, result) in out.iter_mut().enumerate() {
        *result = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

pub fn validate(bytes: &[u8], public_key: &[u8; 32]) -> Result<Candidate> {
    ensure!(bytes.len() as u64 <= MAX_META, "update_metadata_too_large");
    let frame: Envelope =
        serde_json::from_slice(bytes).map_err(|_| anyhow::anyhow!("invalid_update_manifest"))?;
    let sig = decode_hex::<64>(&frame.signature).context("invalid_update_signature")?;
    // Parse fields only after cryptographic authentication.
    signature::UnparsedPublicKey::new(&signature::ED25519, public_key)
        .verify(frame.document.as_bytes(), &sig)
        .map_err(|_| anyhow::anyhow!("invalid_update_signature"))?;
    parse_document(&frame.document)
}

fn parse_document(document: &str) -> Result<Candidate> {
    let data: Document =
        serde_json::from_str(document).map_err(|_| anyhow::anyhow!("invalid_update_manifest"))?;
    ensure!(
        data.schema == 1
            && data.channel == CHANNEL
            && data.upgrade_code.eq_ignore_ascii_case(UPGRADE_CODE)
            && data.target == TARGET,
        "wrong_update_package"
    );
    let version = Version::parse(&data.version).context("invalid_update_version")?;
    ensure!(
        data.installer_name == installer_name(version),
        "invalid_installer_filename"
    );
    ensure!(
        (1..=MAX_INSTALLER).contains(&data.installer_size),
        "invalid_installer_size"
    );
    Ok(Candidate {
        version,
        file_name: data.installer_name,
        hash: decode_hex::<32>(&data.installer_sha256).context("invalid_installer_hash")?,
        size: data.installer_size,
    })
}

pub fn installer_name(version: Version) -> String {
    format!("relay-rs-{version}-windows-x64-desktop-preview.msi")
}

pub fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        text.push(char::from(HEX[usize::from(byte >> 4)]));
        text.push(char::from(HEX[usize::from(byte & 0xf)]));
    }
    text
}

/// Construct the exact UTF-8 text a publisher must sign, without a BOM or added newline.
pub fn unsigned_document(
    version: Version,
    name: &str,
    bytes: u64,
    hash: &[u8; 32],
) -> Result<Vec<u8>> {
    let document = serde_json::to_string(&Document {
        schema: 1,
        channel: CHANNEL.into(),
        upgrade_code: UPGRADE_CODE.into(),
        target: TARGET.into(),
        version: version.to_string(),
        installer_name: name.into(),
        installer_sha256: encode_hex(hash),
        installer_size: bytes,
    })?;
    parse_document(&document)?;
    Ok(document.into_bytes())
}

/// Bind a detached, raw Ed25519 signature to the original UTF-8 bytes.
/// Validate with the same parser and trust check used by the installed preview.
pub fn signed_envelope(
    document: &[u8],
    raw_signature: &[u8; 64],
    public_key: &[u8; 32],
) -> Result<Vec<u8>> {
    ensure!(
        document.len() as u64 <= MAX_META,
        "update_metadata_too_large"
    );
    let document = std::str::from_utf8(document).context("invalid_update_manifest")?;
    let bytes = serde_json::to_vec(&Envelope {
        document: document.into(),
        signature: encode_hex(raw_signature),
    })?;
    validate(&bytes, public_key)?;
    Ok(bytes)
}
