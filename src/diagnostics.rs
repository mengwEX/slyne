//! Opt-in, pinned loopback observations from a Relay-owned Mihomo session.
use crate::live_nodes::{self, Apply, Group, Roster};
use crate::managed_listener::Scope;
use anyhow::{Context, Result, ensure};
use reqwest::blocking::{Client, Response};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Read},
    net::{Ipv4Addr, TcpListener},
    path::{Path, PathBuf},
    time::Duration,
};

const MAX_STATE: u64 = 65_536;
const MAX_GROUP: u64 = 65_536;
const MAX_SNAPSHOT: u64 = 1_048_576;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    port: u16,
    certificate: String,
    bearer: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    schema: u32,
    endpoint: Option<Endpoint>,
    #[serde(default)]
    live: Option<Roster>,
    #[serde(default)]
    observe: Option<bool>,
}
pub struct Session {
    state_path: PathBuf,
    endpoint: Endpoint,
    live: Option<Roster>,
    observe: bool,
    scope: Scope,
    _lock: File,
}
fn derived(profile: &Path, suffix: &str) -> Result<PathBuf> {
    let mut file = profile
        .file_name()
        .context("invalid_diagnostics_profile")?
        .to_os_string();
    file.push(suffix);
    Ok(profile.with_file_name(file))
}
fn save(path: &Path, endpoint: Option<&Endpoint>, live: Option<&Roster>, observe: bool) -> Result<()> {
    let mut state = json!({"schema":1,"endpoint":endpoint});
    if let Some(roster) = live {
        state["live"] = serde_json::to_value(roster)?;
        state["observe"] = json!(observe);
    }
    let bytes = serde_json::to_vec(&state)?;
    ensure!(bytes.len() as u64 <= MAX_STATE, "diagnostics_state_too_large");
    crate::desktop::write_private(path, &bytes)
    .map_err(|_| anyhow::anyhow!("diagnostics_state_write_failed"))
}
fn client(ep: &Endpoint, timeout: Duration) -> Result<Client> {
    ensure!(
        ep.port >= 1024
            && ep.bearer.len() == 64
            && ep.bearer.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid_diagnostics_endpoint"
    );
    let cert = reqwest::Certificate::from_pem(ep.certificate.as_bytes())
        .context("invalid_diagnostics_certificate")?;
    Ok(Client::builder()
        .timeout(timeout)
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .tls_built_in_root_certs(false)
        .add_root_certificate(cert)
        .build()?)
}
fn get(c: &Client, ep: &Endpoint, path: &'static str) -> Result<Response> {
    Ok(c.get(format!("https://127.0.0.1:{}{path}", ep.port))
        .bearer_auth(&ep.bearer)
        .send()?
        .error_for_status()?)
}
fn read_state(profile: &Path) -> Result<Option<State>> {
    read_state_scoped(profile, Scope::Local)
}
fn read_state_scoped(profile: &Path, scope: Scope) -> Result<Option<State>> {
    let f = match File::open(derived(profile, &scope.suffix(".observations.json"))?) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut bytes = Vec::new();
    f.take(MAX_STATE + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_STATE,
        "diagnostics_state_too_large"
    );
    let out: State = serde_json::from_slice(&bytes)?;
    ensure!(out.schema == 1, "unknown_diagnostics_state_schema");
    Ok(Some(out))
}
impl Session {
    pub fn id(&self) -> String {
        session_id(&self.endpoint)
    }

    pub fn prepare(
        profile: &Path,
        yaml: &mut String,
        observe: bool,
        live: Option<Roster>,
        scope: Scope,
    ) -> Result<Self> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(derived(profile, &scope.suffix(".observations.lock"))?)
            .map_err(|_| anyhow::anyhow!("diagnostics_lock_unavailable"))?;
        lock.try_lock()
            .map_err(|_| anyhow::anyhow!("diagnostics_session_already_owned"))?;
        let state_path = derived(profile, &scope.suffix(".observations.json"))?;
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
            .local_addr()?
            .port();
        let mut secret = [0u8; 32];
        SystemRandom::new()
            .fill(&mut secret)
            .map_err(|_| anyhow::anyhow!("diagnostics_entropy_unavailable"))?;
        let bearer = secret
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let rcgen::CertifiedKey { cert, key_pair } =
            rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()])
                .map_err(|_| anyhow::anyhow!("diagnostics_certificate_creation_failed"))?;
        let certificate = cert.pem();
        let mut cfg: serde_yaml_ng::Value = serde_yaml_ng::from_str(yaml)?;
        cfg["external-controller-tls"] = format!("127.0.0.1:{port}").into();
        cfg["secret"] = bearer.clone().into();
        if observe {
            cfg["log-level"] = "info".into();
        }
        cfg["tls"] = serde_yaml_ng::to_value(
            json!({"certificate":certificate,"private-key":key_pair.serialize_pem()}),
        )?;
        *yaml = serde_yaml_ng::to_string(&cfg)?;
        Ok(Self {
            state_path,
            endpoint: Endpoint {
                port,
                certificate,
                bearer,
            },
            observe,
            live,
            scope,
            _lock: lock,
        })
    }
    pub fn publish_when_ready(&self) -> Result<()> {
        let c = client(&self.endpoint, Duration::from_millis(300))?;
        for _ in 0..10 {
            let ready = match &self.live {
                Some(roster) => read_group(&c, &self.endpoint).is_ok_and(|g| {
                    roster.verify(&g).is_ok_and(|now| {
                        roster.aliases.get(&roster.initial).is_some_and(|initial| initial.key == now.key)
                    })
                }),
                None if self.scope == Scope::ProxyIngress => is_proxy_ingress_policy(&c, &self.endpoint).unwrap_or(false),
                None => get(&c, &self.endpoint, "/connections").is_ok(),
            };
            if ready {
                return save(&self.state_path, Some(&self.endpoint), self.live.as_ref(), self.observe);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if self.scope == Scope::ProxyIngress {
            anyhow::bail!("proxy_ingress_policy_unverified")
        }
        anyhow::bail!("diagnostics_owned_controller_unreachable")
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = save(&self.state_path, None, None, false);
    }
}

#[derive(Deserialize)]
struct Snapshot {
    #[serde(rename = "uploadTotal")]
    upload: u64,
    #[serde(rename = "downloadTotal")]
    download: u64,
    connections: Option<Vec<Connection>>,
}
#[derive(Deserialize)]
struct Connection {
    upload: u64,
    download: u64,
    rule: Option<String>,
    #[serde(default)]
    chains: Vec<String>,
}
#[derive(Deserialize)]
struct Traffic {
    up: u64,
    down: u64,
}
#[derive(Deserialize)]
struct LogFrame {
    #[serde(rename = "type")]
    level: String,
    payload: String,
}
fn allowed_rule(value: Option<&str>) -> &'static str {
    match value {
        Some("Domain") => "domain",
        Some("DomainSuffix") => "domain_suffix",
        Some("IPCIDR" | "IPCIDR6" | "SrcIPCIDR") => "cidr",
        Some("GeoSite" | "GeoIP") => "geo",
        Some("Match") => "default",
        _ => "unknown",
    }
}
fn route(chains: &[String]) -> &'static str {
    if chains.len() == 1 && chains[0] == "DIRECT" {
        return "direct";
    }
    if chains.len() == 2
        && chains.iter().any(|n| n == "DEV")
        && chains.iter().any(|n| {
            n.strip_prefix("Node-")
                .is_some_and(|s| s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit()))
        })
    {
        return "upstream";
    }
    "unknown"
}
fn base(name: &str) -> Value {
    json!({"schema":1,"ok":true,"state":name,"live":name=="observed","scope":"relay_loopback"})
}
fn actual_snapshot(c: &Client, ep: &Endpoint) -> Result<Value> {
    let response = get(c, ep, "/connections")?;
    let mut bytes = Vec::new();
    response.take(MAX_SNAPSHOT + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_SNAPSHOT,
        "diagnostics_snapshot_too_large"
    );
    let data: Snapshot = serde_json::from_slice(&bytes)?;
    let entries = data.connections.unwrap_or_default();
    let mut value = base("observed");
    value["totals"] = json!({"upload_bytes":data.upload,"download_bytes":data.download});
    value["connection_count"] = json!(entries.len());
    value["connections"] = json!(
        entries
            .iter()
            .take(128)
            .map(|v| json!({
                "upload_bytes":v.upload,"download_bytes":v.download,"route":route(&v.chains),
                "rule":allowed_rule(v.rule.as_deref())
            }))
            .collect::<Vec<_>>()
    );
    value["rate"] = (|| -> Option<Value> {
        let stream = get(c, ep, "/traffic").ok()?;
        let mut line = Vec::new();
        BufReader::new(stream)
            .take(4096)
            .read_until(b'\n', &mut line)
            .ok()?;
        let rate: Traffic = serde_json::from_slice(&line).ok()?;
        Some(json!({"upload_bps":rate.up,"download_bps":rate.down}))
    })()
    .unwrap_or(Value::Null);
    Ok(value)
}
fn actual_logs(c: &Client, ep: &Endpoint) -> Result<Value> {
    get(c, ep, "/connections")?;
    // Mihomo flushes the log response only when an event exists. A quiet, still-authenticated
    // sampling window is an empty observation, not zero fabricated logs or loss of identity.
    let stream = match get(c, ep, "/logs?level=info") {
        Ok(stream) => stream,
        Err(e)
            if e.downcast_ref::<reqwest::Error>()
                .is_some_and(|e| e.is_timeout()) =>
        {
            get(c, ep, "/connections")?;
            let mut value = base("observed");
            value["events"] = json!([]);
            value["retained"] = json!(false);
            return Ok(value);
        }
        Err(e) => return Err(e),
    };
    let mut reader = BufReader::new(stream).take(64 * 1024);
    let mut entries = Vec::new();
    let mut line = Vec::new();
    while entries.len() < 24 {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => (),
        }
        let Ok(log) = serde_json::from_slice::<LogFrame>(&line) else {
            continue;
        };
        let level = match log.level.as_str() {
            "info" => "info",
            "warning" => "warning",
            "error" => "error",
            _ => continue,
        };
        let kind = if log.payload.starts_with("[TCP]") && log.payload.contains(" match ") {
            "tcp_route_observed"
        } else if log.payload.starts_with("[UDP]") && log.payload.contains(" match ") {
            "udp_route_observed"
        } else {
            "engine_message_redacted"
        };
        entries.push(json!({"level":level,"kind":kind}));
    }
    let mut value = base("observed");
    value["events"] = json!(entries);
    value["retained"] = json!(false);
    Ok(value)
}

fn session_id(ep: &Endpoint) -> String {
    use ring::digest;
    digest::digest(&digest::SHA256, ep.certificate.as_bytes()).as_ref()
        .iter().map(|b| format!("{b:02x}")).collect()
}

fn read_group(c: &Client, ep: &Endpoint) -> Result<Group> {
    let mut bytes = Vec::new();
    get(c, ep, "/proxies/DEV")
        .map_err(|_| anyhow::anyhow!("live_node_controller_unavailable"))?
        .take(MAX_GROUP + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| anyhow::anyhow!("live_node_controller_unavailable"))?;
    ensure!(bytes.len() as u64 <= MAX_GROUP, "invalid_live_node_group");
    serde_json::from_slice(&bytes).context("invalid_live_node_group")
}

fn is_proxy_ingress_policy(c: &Client, ep: &Endpoint) -> Result<bool> {
    let mut bytes = Vec::new();
    get(c, ep, "/rules")?.take(MAX_GROUP + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_GROUP, "proxy_ingress_policy_unverified");
    let doc: Value = serde_json::from_slice(&bytes)?;
    let valid_rules = doc["rules"].as_array().is_some_and(|rules| {
        let expected = crate::config::PROXY_INGRESS_TARGETS;
        rules.len() == expected.len() && rules.iter().zip(expected).all(|(r, proxy)| {
            r["type"].as_str() == Some("Match")
                && r["proxy"].as_str() == Some(proxy)
                && r["extra"]["disabled"].as_bool() != Some(true)
        })
    });
    Ok(valid_rules && read_group(c, ep)?.is_proxy_ingress_selector())
}

pub fn node_status(profile: &Path) -> Value {
    let reply = (|| -> Result<Value> {
        let Some(state) = read_state(profile)? else {
            return Ok(live_nodes::view("not_enabled", None, None, false, false));
        };
        let Some(ep) = state.endpoint else {
            return Ok(live_nodes::view("stopped", None, None, false, false));
        };
        let Some(roster) = state.live else {
            return Ok(live_nodes::view("not_enabled", None, None, false, false));
        };
        let c = client(&ep, Duration::from_millis(950))?;
        let group = read_group(&c, &ep)?;
        let current = roster.verify(&group)?;
        let mut out = live_nodes::view("active", Some(&session_id(&ep)), Some(current), false, false);
        out["loaded"] = json!(roster.aliases.values().map(|m| &m.key).collect::<Vec<_>>());
        out["current_still_configured"] = json!(crate::sources::member_is_current(profile, current).ok());
        Ok(out)
    })();
    reply.unwrap_or_else(|_| live_nodes::view("unverified", None, None, false, false))
}

pub fn apply_node(profile: &Path, input: Apply) -> Result<Value> {
    // Serialize explicit applies with other applies, source edits and saved preferences.
    // A failed call never writes routing or preference settings as a fallback.
    let _lock = crate::desktop::lock_settings(profile)?;
    let state = read_state(profile)?.context("live_node_switch_not_enabled")?;
    let ep = state.endpoint.context("live_node_session_stopped")?;
    let roster = state.live.context("live_node_switch_not_enabled")?;
    let epoch = session_id(&ep);
    ensure!(epoch == input.if_session, "live_node_session_changed");
    let (alias, chosen) = roster.find(&input.target)?;
    ensure!(crate::sources::member_is_current(profile, chosen)?, "live_node_target_no_longer_configured");
    let c = client(&ep, Duration::from_millis(950))?;
    let group = read_group(&c, &ep)?;
    let previous = roster.verify(&group)?;
    ensure!(previous.key == input.if_current, "live_node_selection_changed");
    if previous.key == chosen.key {
        return Ok(live_nodes::view("active", Some(&epoch), Some(chosen), false, true));
    }

    // The known group only; never accept arbitrary controller paths or aliases from the caller.
    let status = c
        .put(format!("https://127.0.0.1:{}/proxies/DEV", ep.port))
        .bearer_auth(&ep.bearer)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(serde_json::to_vec(&json!({"name":alias}))?)
        .send()
        .map_err(|_| anyhow::anyhow!("live_node_switch_unconfirmed"))?
        .status();
    ensure!(status == reqwest::StatusCode::NO_CONTENT, "live_node_switch_unconfirmed");
    let group = read_group(&c, &ep).map_err(|_| anyhow::anyhow!("live_node_switch_unconfirmed"))?;
    let now = roster.verify(&group).map_err(|_| anyhow::anyhow!("live_node_switch_unconfirmed"))?;
    ensure!(now.key == chosen.key, "live_node_switch_unconfirmed");
    Ok(live_nodes::view("active", Some(&epoch), Some(now), true, true))
}

pub fn sample(profile: &Path, logs: bool) -> Value {
    let result = (|| -> Result<Value> {
        let Some(state) = read_state(profile)? else {
            return Ok(base("not_enabled"));
        };
        let Some(ep) = state.endpoint else {
            return Ok(base("stopped"));
        };
        if state.observe == Some(false) {
            return Ok(base("not_enabled"));
        }
        let c = client(&ep, Duration::from_millis(1700))?;
        if logs {
            actual_logs(&c, &ep)
        } else {
            actual_snapshot(&c, &ep)
        }
    })()
    .unwrap_or_else(|_| base("unavailable"));
    if !result["live"].as_bool().unwrap_or(false) {
        let mut out = result;
        if logs {
            out["events"] = json!([]);
            out["retained"] = json!(false);
        } else {
            out["totals"] = Value::Null;
            out["rate"] = Value::Null;
            out["connections"] = json!([]);
            out["connection_count"] = Value::Null;
        }
        out
    } else {
        result
    }
}

/// Short authenticated proof of the exact managed controller, not an open-port test.
pub fn verify_listener(profile: &Path, scope: Scope, id: &str, port: u16) -> bool {
    (|| -> Result<bool> {
        let Some(ep) = read_state_scoped(profile, scope)?.and_then(|s| s.endpoint) else {
            return Ok(false);
        };
        if session_id(&ep) != id {
            return Ok(false);
        }
        let c = client(&ep, Duration::from_millis(450))?;
        let mut b = Vec::new();
        get(&c, &ep, "/configs")?
            .take(MAX_SNAPSHOT + 1)
            .read_to_end(&mut b)?;
        ensure!(b.len() as u64 <= MAX_SNAPSHOT, "invalid_listener_config");
        let cfg: Value = serde_json::from_slice(&b)?;
        let local = cfg["mixed-port"].as_u64() == Some(port as u64)
            && cfg["allow-lan"].as_bool() == Some(false)
            && cfg["tun"]["enable"].as_bool() != Some(true);
        if scope == Scope::Local || !local {
            return Ok(local);
        }
        Ok(cfg["mode"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("rule"))
            && is_proxy_ingress_policy(&c, &ep)?)
    })()
    .unwrap_or(false)
}
