//! Metadata-only setup for a user-selected local engine. This never searches PATH,
//! spawns a candidate, guesses compatibility, or changes a live listener.
use crate::{desktop, sources::local_file};
use anyhow::{Result, ensure};
use ring::digest;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, io::Read, path::Path};
use toml_edit::DocumentMut;

const MAX_PROFILE: u64 = 2 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Save {
    if_revision: String,
    path: String,
}

#[derive(Clone, Copy)]
enum Preference<'a> {
    Default,
    Path(&'a str),
    Invalid,
}
impl<'a> Preference<'a> {
    fn from_text(present: bool, text: Option<&'a str>) -> Self {
        match (present, text) {
            (false, _) => Self::Default,
            (true, Some(path)) => Self::Path(path),
            (true, None) => Self::Invalid,
        }
    }
    fn revision(self) -> Option<String> {
        let mut h = digest::Context::new(&digest::SHA256);
        h.update(b"slyne:engine-selection:v1\0");
        match self {
            Self::Default => h.update(b"\0"),
            Self::Path(path) => {
                h.update(b"\x01");
                h.update(path.as_bytes());
            }
            Self::Invalid => return None,
        }
        Some(
            h.finish()
                .as_ref()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
        )
    }
    fn state(self) -> &'static str {
        match self {
            Self::Default => "not_selected",
            Self::Invalid => "invalid_setting",
            Self::Path(value) if !valid_text(value) => "invalid_path",
            Self::Path(value) if !Path::new(value).is_absolute() => "command_unchecked",
            Self::Path(value) => file_state(value),
        }
    }
}
fn valid_text(text: &str) -> bool {
    !text.is_empty() && text.len() <= 4096 && !text.chars().any(char::is_control)
}
fn file_state(text: &str) -> &'static str {
    let path = Path::new(text);
    if !valid_text(text) || !local_file(path) {
        return "invalid_path";
    }
    // Reuse Slyne's explicit local-path boundary. On Windows do not accept
    // scripts, UNC/device paths, or alternate data streams through this picker.
    #[cfg(windows)]
    if !path
        .extension()
        .and_then(|name| name.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        || path.components().any(|p| {
            matches!(p, std::path::Component::Normal(name)
                if name.to_str().is_some_and(|s| s.contains(':')))
        })
    {
        return "invalid_path";
    }
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return "file_missing",
        Err(_) => return "file_unreadable",
    };
    if !metadata.is_file() {
        return "file_not_executable";
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return "file_not_executable";
        }
    }
    "file_present"
}
fn wire(pref: Preference<'_>, state: &str, changed: bool) -> Value {
    json!({
        "scope": "explicit_local_engine_setting",
        "state": state,
        "revision": pref.revision(),
        "metadata_only": true,
        "compatibility_checked": false,
        "executed": false,
        "applied_live": false,
        "changed": changed,
    })
}
pub(crate) fn inspect(settings: &toml::Table) -> Value {
    let core = settings.get("core");
    let pref = Preference::from_text(core.is_some(), core.and_then(toml::Value::as_str));
    wire(pref, pref.state(), false)
}

fn read_document(path: &Path) -> Result<DocumentMut> {
    // Do not silently replace a symlink (and split the user's profile).
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() => (),
        Ok(_) => anyhow::bail!("engine_profile_not_regular"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(DocumentMut::new()),
        Err(_) => anyhow::bail!("engine_profile_unreadable"),
    }
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(DocumentMut::new()),
        Err(_) => anyhow::bail!("engine_profile_unreadable"),
    };
    ensure!(
        file.metadata().is_ok_and(|m| m.is_file()),
        "engine_profile_unreadable"
    );
    let mut bytes = Vec::new();
    file.take(MAX_PROFILE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| anyhow::anyhow!("engine_profile_unreadable"))?;
    ensure!(
        bytes.len() as u64 <= MAX_PROFILE,
        "engine_profile_too_large"
    );
    std::str::from_utf8(&bytes)
        .ok()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| anyhow::anyhow!("engine_profile_invalid"))
}

pub(crate) fn save(profile: &Path, input: Save) -> Result<Value> {
    ensure!(
        valid_text(&input.path) && local_file(Path::new(&input.path)),
        "engine_invalid_path"
    );
    ensure!(
        input.if_revision.len() == 64
            && input
                .if_revision
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "engine_invalid_revision"
    );
    let _lock = desktop::lock_settings(profile)
        .map_err(|_| anyhow::anyhow!("engine_profile_unwritable"))?;
    let mut doc = read_document(profile)?;
    let core = doc.get("core");
    let pref = Preference::from_text(core.is_some(), core.and_then(toml_edit::Item::as_str));
    let revision = pref
        .revision()
        .ok_or_else(|| anyhow::anyhow!("engine_profile_invalid"))?;
    ensure!(revision == input.if_revision, "engine_selection_changed");
    match file_state(&input.path) {
        "file_present" => (),
        "file_missing" => anyhow::bail!("engine_file_missing"),
        "file_unreadable" => anyhow::bail!("engine_file_unreadable"),
        "file_not_executable" => anyhow::bail!("engine_file_not_executable"),
        _ => anyhow::bail!("engine_invalid_path"),
    }
    let changed = !matches!(pref, Preference::Path(prior) if prior == input.path);
    if changed {
        let mut value = toml_edit::Value::from(input.path.as_str());
        if let Some(old) = doc.get("core").and_then(toml_edit::Item::as_value) {
            *value.decor_mut() = old.decor().clone();
        }
        doc.insert("core", toml_edit::Item::Value(value));
        desktop::write_private(profile, doc.to_string().as_bytes())
            .map_err(|_| anyhow::anyhow!("engine_profile_unwritable"))?;
    }
    Ok(json!({
        "schema": 1, "ok": true,
        "engine_setup": wire(Preference::Path(&input.path), "file_present", changed)
    }))
}
