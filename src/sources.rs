//! Independent, user-owned source snapshots. Each mutation is lock-protected and atomic.
use crate::{
    config,
    desktop::{lock_settings, write_private},
};
use anyhow::{Result, ensure};
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_STORE: u64 = 16 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Store {
    schema: u32,
    sources: BTreeMap<String, Source>,
    selection: Option<Selection>,
}
impl Default for Store {
    fn default() -> Self {
        Self {
            schema: 1,
            sources: BTreeMap::new(),
            selection: None,
        }
    }
}
#[derive(Serialize, Deserialize)]
struct Source {
    // Private per-source mutation sequence. Old snapshots deserialize as generation zero.
    #[serde(default)]
    generation: u64,
    label: String,
    nodes: Vec<Node>,
    #[serde(default)]
    allowance: Option<crate::allowance::Report>,
}
#[derive(Serialize, Deserialize)]
struct Node {
    id: String,
    label: String,
    fingerprint: String,
    config: serde_yaml_ng::Value,
}
#[derive(Serialize, Deserialize)]
struct Selection {
    source_id: String,
    node_id: String,
    fingerprint: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Import {
    source_id: String,
    label: String,
    source: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pick {
    source_id: String,
    node_id: String,
}

fn path_of(profile: &Path) -> Result<PathBuf> {
    let mut name = profile
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("invalid_profile_path"))?
        .to_os_string();
    name.push(".sources.json");
    Ok(profile.with_file_name(name))
}

fn read(profile: &Path) -> Result<Option<Store>> {
    let f = match fs::File::open(path_of(profile)?) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => anyhow::bail!("source_store_unreadable"),
    };
    let mut bytes = Vec::new();
    f.take(MAX_STORE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| anyhow::anyhow!("source_store_unreadable"))?;
    ensure!(bytes.len() as u64 <= MAX_STORE, "source_store_too_large");
    let out: Store =
        serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("invalid_source_store"))?;
    ensure!(out.schema == 1, "unsupported_source_store");
    Ok(Some(out))
}

fn save(profile: &Path, store: &Store) -> Result<()> {
    let data =
        serde_json::to_vec(store).map_err(|_| anyhow::anyhow!("source_store_encode_failed"))?;
    ensure!(data.len() as u64 <= MAX_STORE, "source_store_too_large");
    write_private(&path_of(profile)?, &data)
        .map_err(|_| anyhow::anyhow!("source_store_write_failed"))
}

fn id_is_valid(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 48
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

fn public_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 120
        && label
            .chars()
            .all(|c| c.is_alphanumeric() || " -_.()".contains(c))
}

pub(crate) fn local_file(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        matches!(path.components().next(), Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    }
    #[cfg(not(windows))]
    true
}

fn new_id() -> Result<String> {
    let mut bytes = [0u8; 16];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| anyhow::anyhow!("node_identity_unavailable"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn same_selection(store: &Store) -> Option<&Node> {
    let s = store.selection.as_ref()?;
    store
        .sources
        .get(&s.source_id)?
        .nodes
        .iter()
        .find(|n| n.id == s.node_id && n.fingerprint == s.fingerprint)
}

fn inventory(store: &Store) -> Value {
    let sources: Vec<Value> = store.sources.iter().map(|(id, s)| {
        let nodes: Vec<Value> = s.nodes.iter().map(|n| json!({"id":n.id,"label":n.label})).collect();
        json!({"id":id,"label":s.label,"nodes":nodes,"allowance":s.allowance.as_ref().map(crate::allowance::Report::view).unwrap_or_else(||crate::allowance::Report::default().view())})
    }).collect();
    let selection = store.selection.as_ref().map(|s| {
        json!({
            "source_id":s.source_id, "node_id":s.node_id,
            "state":if same_selection(store).is_some() {"available"} else {"missing"}
        })
    });
    json!({"schema":1,"ok":true,"sources":sources,"selection":selection,"applied_live":false,
        "source_capabilities":{"https_import":true,"https_refresh":true,"address_stored":false}})
}

pub fn list(profile: &Path) -> Result<Value> {
    Ok(inventory(&read(profile)?.unwrap_or_default()))
}

/// Non-secret preference for a planned browser trace. None means legacy ordinal selection.
pub fn preference(profile: &Path) -> Result<Option<Value>> {
    Ok(read(profile)?.map(|s| match s.selection.as_ref() {
        Some(p) => json!({"source_id":p.source_id, "node_id":p.node_id,
            "state":if same_selection(&s).is_some() {"available"} else {"missing"}}),
        None => json!({"state":"unselected"}),
    }))
}

pub fn configured(profile: &Path) -> Result<bool> {
    Ok(read(profile)?.is_some_and(|s| !s.sources.is_empty()))
}

pub fn select(profile: &Path, pick: Pick) -> Result<Value> {
    let _lock = lock_settings(profile)?;
    let mut store = read(profile)?.ok_or_else(|| anyhow::anyhow!("source_not_found"))?;
    let node = store
        .sources
        .get(&pick.source_id)
        .and_then(|p| p.nodes.iter().find(|n| n.id == pick.node_id))
        .ok_or_else(|| anyhow::anyhow!("node_not_found_in_source"))?;
    store.selection = Some(Selection {
        source_id: pick.source_id,
        node_id: pick.node_id,
        fingerprint: node.fingerprint.clone(),
    });
    save(profile, &store)?;
    Ok(inventory(&store))
}

fn display_label(raw: &serde_yaml_ng::Value) -> String {
    let Some(label) = raw
        .get("name")
        .and_then(serde_yaml_ng::Value::as_str)
        .map(str::trim)
    else {
        return "Unnamed node".into();
    };
    let secret_fields = [
        "server",
        "password",
        "username",
        "uuid",
        "obfs-password",
        "protocol-param",
        "obfs-param",
    ];
    if public_label(label)
        && !secret_fields.iter().any(|f| {
            raw.get(f)
                .and_then(serde_yaml_ng::Value::as_str)
                .is_some_and(|s| {
                    !s.is_empty() && (label == s || (s.len() >= 4 && label.contains(s)))
                })
        })
    {
        label.into()
    } else {
        "Unnamed node".into()
    }
}

// Legacy format is merely the first local-file adapter. Store/CLI identity is format neutral.
fn read_local_adapter(
    source: &Path,
) -> Result<(Vec<(String, String, serde_yaml_ng::Value)>, usize)> {
    ensure!(
        local_file(source) && source.is_file(),
        "source_requires_absolute_local_file"
    );
    let bytes = config::read_bounded(
        fs::File::open(source).map_err(|_| anyhow::anyhow!("source_file_unreadable"))?,
    )
    .map_err(|_| anyhow::anyhow!("source_file_unreadable_or_too_large"))?;
    parse_adapter(&bytes)
}

type Entries = Vec<(String, String, serde_yaml_ng::Value)>;
fn parse_adapter(bytes: &[u8]) -> Result<(Entries, usize)> {
    let raw = config::parse_subscription(bytes)
        .map_err(|_| anyhow::anyhow!("unsupported_source_format"))?;
    let mut out = Vec::new();
    let mut skipped = 0;
    for entry in &raw {
        let Ok((mut cleaned, _)) = config::sanitize_nodes(vec![entry.clone()]) else {
            skipped += 1;
            continue;
        };
        let node = cleaned.pop().expect("sanitizer must return one node");
        // Strip label before fingerprinting. The sanitizer already supplies a canonical internal name;
        // JSON roundtrip uses sorted object keys regardless of upstream key ordering.
        let canonical =
            serde_json::to_value(&node).map_err(|_| anyhow::anyhow!("invalid_node_value"))?;
        let bytes =
            serde_json::to_vec(&canonical).map_err(|_| anyhow::anyhow!("invalid_node_value"))?;
        let fingerprint: String = digest::digest(&digest::SHA256, &bytes)
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if out.iter().any(|(key, _, _)| *key == fingerprint) {
            skipped += 1;
        } else {
            out.push((fingerprint, display_label(entry), node));
        }
    }
    // An explicit empty node list means removals. A malformed/nonempty unusable refresh never erases last good data.
    ensure!(raw.is_empty() || !out.is_empty(), "no_supported_nodes");
    Ok((out, skipped))
}

fn validate(input: &Import) -> Result<()> {
    ensure!(
        id_is_valid(&input.source_id) && public_label(input.label.trim()),
        "invalid_public_source_identity"
    );
    Ok(())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refresh {
    source_id: String,
    source: String,
}
fn provider_client(profile: &Path) -> Result<reqwest::blocking::Client> {
    let settings = crate::desktop::read_settings(profile)?;
    let proxy = settings
        .get("bootstrap_proxy")
        .map(|v| {
            v.as_str()
                .ok_or_else(|| anyhow::anyhow!("invalid_source_download_proxy"))
        })
        .transpose()?;
    config::subscription_transport(proxy)?
        .build()
        .map_err(|_| anyhow::anyhow!("provider_transport_unavailable"))
}
/// Refresh an existing source without repeating the label, inventing a provider
/// address, storing its credential, or silently replacing a different source.
pub fn refresh(profile: &Path, input: Refresh) -> Result<Value> {
    ensure!(
        id_is_valid(&input.source_id),
        "invalid_public_source_identity"
    );
    ensure!(
        input
            .source
            .get(..8)
            .is_some_and(|s| s.eq_ignore_ascii_case("https://")),
        "source_requires_https"
    );
    let client = provider_client(profile)?;
    let item = Import {
        source_id: input.source_id,
        label: String::new(),
        source: input.source,
    };
    sync_https(profile, item, &client, true)
}

fn next_generation(current: u64) -> Result<u64> {
    current
        .checked_add(1)
        .ok_or_else(|| anyhow::anyhow!("source_generation_exhausted"))
}
/// Only an explicit URL supplied to this request is fetched; credentials/URL are
/// never copied into the source store, diagnostic output, or log.
pub fn import(profile: &Path, input: Import) -> Result<Value> {
    validate(&input)?;
    if input
        .source
        .get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
    {
        let client = provider_client(profile)?;
        return import_https(profile, input, &client);
    }
    ensure!(
        !input.source.contains("://"),
        "source_requires_https_or_absolute_local_file"
    );
    let (entries, skipped) = read_local_adapter(Path::new(&input.source))?;
    commit_snapshot(profile, input, entries, skipped, None)
}
fn import_https(
    profile: &Path,
    input: Import,
    client: &reqwest::blocking::Client,
) -> Result<Value> {
    validate(&input)?;
    sync_https(profile, input, client, false)
}
fn sync_https(
    profile: &Path,
    mut input: Import,
    client: &reqwest::blocking::Client,
    existing_only: bool,
) -> Result<Value> {
    // Capture only this source before I/O. A slow result must not overwrite a
    // newer edit; other readers/writers are never blocked by the download.
    let state = read(profile)?;
    let previous = state.as_ref().and_then(|s| s.sources.get(&input.source_id));
    if existing_only {
        input.label = previous
            .ok_or_else(|| anyhow::anyhow!("source_not_found"))?
            .label
            .clone();
    }
    let expected = previous.map(|s| s.generation);
    drop(state);
    let response = config::fetch_provider(client, &input.source)?;
    let (entries, skipped) = parse_adapter(&response.bytes)?;
    let id = input.source_id.clone();
    let mut result = commit_snapshot(
        profile,
        input,
        entries,
        skipped,
        Some((expected, response.allowance)),
    )?;
    result["refreshed_source_id"] = json!(id);
    result["address_stored"] = json!(false);
    Ok(result)
}
fn commit_snapshot(
    profile: &Path,
    input: Import,
    entries: Entries,
    skipped: usize,
    remote: Option<(Option<u64>, crate::allowance::Report)>,
) -> Result<Value> {
    let label = input.label.trim();
    let _lock = lock_settings(profile)?;
    let mut store = read(profile)?.unwrap_or_default();
    let former = store.sources.get(&input.source_id);
    if let Some((expected, _)) = &remote {
        ensure!(
            former.map(|s| s.generation) == *expected,
            "source_changed_during_refresh"
        );
    }
    ensure!(
        former.is_some() || store.sources.len() < 32,
        "too_many_sources"
    );
    let generation = next_generation(former.map_or(0, |s| s.generation))?;
    let mut nodes = Vec::new();
    for (fingerprint, label, config) in entries {
        let id = match former
            .and_then(|s| s.nodes.iter().find(|n| n.fingerprint == fingerprint))
            .map(|n| n.id.clone())
        {
            Some(id) => id,
            None => match store
                .selection
                .as_ref()
                .filter(|s| s.source_id == input.source_id && s.fingerprint == fingerprint)
            {
                Some(s) => s.node_id.clone(),
                None => new_id()?,
            },
        };
        nodes.push(Node {
            id,
            label,
            fingerprint,
            config,
        });
    }
    let former_allowance = store
        .sources
        .remove(&input.source_id)
        .and_then(|s| s.allowance);
    // Local node-only imports retain an explicit prior report. A fresh provider
    // response always supplies a new report, even when it explicitly yields unknown.
    let allowance = remote.map(|(_, report)| report).or(former_allowance);
    store.sources.insert(
        input.source_id,
        Source {
            generation,
            label: label.into(),
            nodes,
            allowance,
        },
    );
    save(profile, &store)?;
    let mut result = inventory(&store);
    result["skipped"] = json!(skipped);
    Ok(result)
}

/// Freeze the currently imported candidates with private, unambiguous engine aliases.
pub(crate) fn live_snapshot(profile: &Path) -> Result<(Vec<serde_yaml_ng::Value>, usize, crate::live_nodes::Roster)> {
    use crate::live_nodes::{Key, MAX_NODES, Member, Roster};
    let store = read(profile)?.ok_or_else(|| anyhow::anyhow!("live_nodes_require_imported_sources"))?;
    let pick = store.selection.as_ref().ok_or_else(|| anyhow::anyhow!("no_source_node_selected"))?;
    ensure!(same_selection(&store).is_some(), "selected_source_node_missing");
    ensure!(store.sources.values().map(|s| s.nodes.len()).sum::<usize>() <= MAX_NODES,
        "too_many_nodes_for_live_switch");

    let mut nodes = Vec::new();
    let mut roster = Roster::new();
    let mut selected = 0;
    for (source_id, source) in &store.sources {
        for node in &source.nodes {
            let member = Member {
                key: Key { source_id: source_id.clone(), node_id: node.id.clone() },
                fingerprint: node.fingerprint.clone(),
            };
            let initial = source_id == &pick.source_id && node.id == pick.node_id;
            let name = roster.add(member, initial)?;
            let mut config = node.config.clone();
            config["name"] = name.into();
            nodes.push(config);
            if initial { selected = nodes.len(); }
        }
    }
    ensure!(selected != 0, "selected_source_node_missing");
    Ok((nodes, selected, roster))
}

pub(crate) fn member_is_current(profile: &Path, member: &crate::live_nodes::Member) -> Result<bool> {
    Ok(read(profile)?.is_some_and(|s| s.sources.get(&member.key.source_id)
        .is_some_and(|source| source.nodes.iter().any(|n| n.id == member.key.node_id
            && n.fingerprint == member.fingerprint))))
}

/// A configured multi-source store is authoritative. Never silently return to ordinal/legacy routing.
pub fn effective_node(profile: &Path) -> Result<Option<serde_yaml_ng::Value>> {
    let Some(store) = read(profile)? else {
        return Ok(None);
    };
    ensure!(store.selection.is_some(), "no_source_node_selected");
    Ok(Some(
        same_selection(&store)
            .ok_or_else(|| anyhow::anyhow!("selected_source_node_missing"))?
            .config
            .clone(),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllowanceInput {
    source_id: String,
    metadata_file: String,
}

pub fn import_allowance(profile: &Path, input: AllowanceInput) -> Result<Value> {
    ensure!(
        id_is_valid(&input.source_id),
        "invalid_public_source_identity"
    );
    // Confirm the source already exists before opening any user-selected file.
    ensure!(
        read(profile)?.is_some_and(|s| s.sources.contains_key(&input.source_id)),
        "source_not_found"
    );
    let report = crate::allowance::read(Path::new(&input.metadata_file))?;
    let _lock = lock_settings(profile)?;
    let mut store = read(profile)?.ok_or_else(|| anyhow::anyhow!("source_not_found"))?;
    let source = store
        .sources
        .get_mut(&input.source_id)
        .ok_or_else(|| anyhow::anyhow!("source_not_found"))?;
    source.generation = next_generation(source.generation)?;
    source.allowance = Some(report);
    save(profile, &store)?;
    Ok(inventory(&store))
}

#[cfg(test)]
#[path = "sources_https_tests.rs"]
mod https_tests;
