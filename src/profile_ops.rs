//! Stdin/JSON API for explicitly scoped browser policies. Never edits an installed browser.
use crate::browser::{Profile, Rule};
use crate::desktop::{lock_settings, write_private};
use anyhow::{Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ring::digest;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs::File, io::Read, path::Path};
use toml_edit::{DocumentMut, Item, Table};

const LIMIT_BYTES: u64 = 2 * 1024 * 1024;
const LIMIT_PROFILES: usize = 64;
const SCOPE: &str = "explicit_browser_profile";
const INLINE_PREFIX: &str = "data:application/x-ns-proxy-autoconfig;base64,";
// Room for the isolated profile path and remaining argv on Windows.
const INLINE_LIMIT: usize = 24 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Save {
    id: String,
    if_revision: Option<String>,
    rules: Vec<Rule>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delete {
    id: String,
    if_revision: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trace {
    id: String,
    hostname: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handoff {
    id: String,
    if_revision: String,
    if_session: String,
}

struct Snapshot {
    document: DocumentMut,
    profiles: BTreeMap<String, Profile>,
    selected: usize,
}
impl Snapshot {
    fn get(path: &Path) -> Result<Self> {
        let mut bytes = Vec::new();
        match File::open(path) {
            Ok(file) => {
                file.take(LIMIT_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|_| anyhow::anyhow!("browser_config_unreadable"))?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => anyhow::bail!("browser_config_unreadable"),
        }
        ensure!(
            bytes.len() as u64 <= LIMIT_BYTES,
            "browser_config_too_large"
        );
        let raw =
            std::str::from_utf8(&bytes).map_err(|_| anyhow::anyhow!("invalid_browser_config"))?;
        let document: DocumentMut = raw
            .parse()
            .map_err(|_| anyhow::anyhow!("invalid_browser_config"))?;
        // Deserialize only the relevant values. Preserve all original text and unrelated settings.
        let profiles: BTreeMap<String, Profile> = match document.get("browser_profiles") {
            Some(item) => {
                let value = item
                    .clone()
                    .into_value()
                    .map_err(|_| anyhow::anyhow!("invalid_browser_profiles"))?;
                let mut doc = DocumentMut::new();
                doc.insert("browser_profiles", Item::Value(value));
                #[derive(Deserialize)]
                struct Only {
                    browser_profiles: BTreeMap<String, Profile>,
                }
                let map: Only = toml_edit::de::from_document(doc)
                    .map_err(|_| anyhow::anyhow!("invalid_browser_profiles"))?;
                map.browser_profiles
            }
            None => BTreeMap::new(),
        };
        ensure!(
            profiles.len() <= LIMIT_PROFILES,
            "too_many_browser_profiles"
        );
        let mut normalized = BTreeMap::new();
        for (id, profile) in profiles {
            validate_id(&id)?;
            normalized.insert(
                id,
                profile
                    .normalized()
                    .map_err(|_| anyhow::anyhow!("invalid_browser_profile_rules"))?,
            );
        }
        let selected = match document.get("select_node") {
            Some(i) => i
                .as_integer()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or_else(|| anyhow::anyhow!("invalid_node_ordinal"))?,
            None => 1,
        };
        Ok(Self {
            document,
            profiles: normalized,
            selected,
        })
    }
    fn commit(&self, path: &Path) -> Result<()> {
        let text = self.document.to_string();
        ensure!(text.len() as u64 <= LIMIT_BYTES, "browser_config_too_large");
        write_private(path, text.as_bytes())
            .map_err(|_| anyhow::anyhow!("browser_config_write_failed"))
    }
}

fn validate_id(id: &str) -> Result<()> {
    ensure!(
        id.len() <= 64
            && id.bytes().next().is_some_and(|c| c.is_ascii_alphanumeric())
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
        "invalid_browser_profile_id"
    );
    Ok(())
}
pub(crate) fn revision(p: &Profile) -> Result<String> {
    let bytes =
        serde_json::to_vec(p).map_err(|_| anyhow::anyhow!("invalid_browser_profile_rules"))?;
    Ok(digest::digest(&digest::SHA256, &bytes)
        .as_ref()
        .iter()
        .map(|n| format!("{n:02x}"))
        .collect())
}
fn item(id: &str, p: &Profile) -> Result<Value> {
    Ok(json!({"id":id,"rules":p.rules,"revision":revision(p)?}))
}
fn envelope(mut data: Value) -> Value {
    let o = data.as_object_mut().expect("constructed object");
    o.insert("schema".into(), json!(1));
    o.insert("ok".into(), json!(true));
    o.insert("scope".into(), json!(SCOPE));
    o.insert("default_route".into(), json!("direct"));
    o.insert("applied_live".into(), json!(false));
    data
}
pub fn list(path: &Path) -> Result<Value> {
    let state = Snapshot::get(path)?;
    let out = state
        .profiles
        .iter()
        .map(|(id, p)| item(id, p))
        .collect::<Result<Vec<_>>>()?;
    Ok(envelope(json!({"profiles":out})))
}

pub fn save(path: &Path, input: Save) -> Result<Value> {
    validate_id(&input.id)?;
    let p = Profile { rules: input.rules }
        .normalized()
        .map_err(|_| anyhow::anyhow!("invalid_browser_profile_rules"))?;
    let _lock = lock_settings(path)?;
    let mut state = Snapshot::get(path)?;
    let old = state.profiles.get(&input.id).map(revision).transpose()?;
    ensure!(
        input.if_revision == old,
        "browser_profile_revision_conflict"
    );
    if old.as_deref() == Some(revision(&p)?.as_str()) {
        return Ok(envelope(
            json!({"profile":item(&input.id,&p)?, "changed":false}),
        ));
    }
    ensure!(
        old.is_some() || state.profiles.len() < LIMIT_PROFILES,
        "too_many_browser_profiles"
    );
    let root = state.document.as_table_mut();
    if !root.contains_key("browser_profiles") {
        root.insert("browser_profiles", Item::Table(Table::new()));
    }
    let profiles = root
        .get_mut("browser_profiles")
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| anyhow::anyhow!("invalid_browser_profiles"))?;
    if !profiles.contains_key(&input.id) {
        profiles.insert(&input.id, Item::Table(Table::new()));
    }
    let target = profiles
        .get_mut(&input.id)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| anyhow::anyhow!("invalid_browser_profiles"))?;
    let value = toml_edit::ser::to_document(&p)
        .map_err(|_| anyhow::anyhow!("invalid_browser_profile_rules"))?
        .remove("rules")
        .and_then(|i| i.into_value().ok())
        .ok_or_else(|| anyhow::anyhow!("invalid_browser_profile_rules"))?;
    target.insert("rules", Item::Value(value));
    state.commit(path)?;
    Ok(envelope(
        json!({"profile":item(&input.id,&p)?, "changed":true}),
    ))
}
pub fn delete(path: &Path, input: Delete) -> Result<Value> {
    validate_id(&input.id)?;
    let _lock = lock_settings(path)?;
    let mut state = Snapshot::get(path)?;
    let p = state
        .profiles
        .get(&input.id)
        .ok_or_else(|| anyhow::anyhow!("browser_profile_not_found"))?;
    ensure!(
        input.if_revision == revision(p)?,
        "browser_profile_revision_conflict"
    );
    state
        .document
        .get_mut("browser_profiles")
        .and_then(Item::as_table_like_mut)
        .and_then(|t| t.remove(&input.id))
        .ok_or_else(|| anyhow::anyhow!("browser_profile_not_found"))?;
    state.commit(path)?;
    Ok(envelope(json!({"deleted":input.id,"changed":true})))
}
pub fn handoff(path: &Path, input: Handoff) -> Result<Value> {
    validate_id(&input.id)?;
    ensure!(
        input.if_revision.len() == 64 && input.if_revision.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid_browser_revision"
    );
    crate::managed_listener::with_browser_session(
        path, &input.id, &input.if_revision, &input.if_session,
        |port| {
            let _settings = lock_settings(path)?;
            let saved = Snapshot::get(path)?;
            let rules = saved.profiles.get(&input.id)
                .ok_or_else(|| anyhow::anyhow!("browser_profile_not_found"))?;
            ensure!(revision(rules)? == input.if_revision, "browser_profile_changed");
            let mut url = String::from(INLINE_PREFIX);
            STANDARD.encode_string(rules.pac(port)?, &mut url);
            ensure!(url.len() <= INLINE_LIMIT, "browser_inline_config_too_large");
            Ok(envelope(json!({"handoff":{
                "id":input.id,"revision":input.if_revision,"listener_session":input.if_session,
                "kind":"inline_pac_url","config_url":url
            }})))
        },
    )
}

pub fn trace(path: &Path, input: Trace) -> Result<Value> {
    validate_id(&input.id)?;
    let state = Snapshot::get(path)?;
    let p = state
        .profiles
        .get(&input.id)
        .ok_or_else(|| anyhow::anyhow!("browser_profile_not_found"))?;
    let mut result = p.trace_configured(&input.id, &input.hostname, state.selected, path)?;
    result["revision"] = json!(revision(p)?);
    Ok(envelope(result))
}
