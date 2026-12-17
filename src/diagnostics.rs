//! Opt-in, pinned loopback observations from a Relay-owned Mihomo session.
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

const MAX_STATE: u64 = 16_384;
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
}
pub struct Session {
    state_path: PathBuf,
    endpoint: Endpoint,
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
fn save(path: &Path, endpoint: Option<&Endpoint>) -> Result<()> {
    crate::desktop::write_private(
        path,
        &serde_json::to_vec(&json!({"schema":1,"endpoint":endpoint}))?,
    )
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
    let f = match File::open(derived(profile, ".observations.json")?) {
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
    pub fn prepare(profile: &Path, yaml: &mut String) -> Result<Self> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(derived(profile, ".observations.lock")?)
            .map_err(|_| anyhow::anyhow!("diagnostics_lock_unavailable"))?;
        lock.try_lock()
            .map_err(|_| anyhow::anyhow!("diagnostics_session_already_owned"))?;
        let state_path = derived(profile, ".observations.json")?;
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
        cfg["log-level"] = "info".into();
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
            _lock: lock,
        })
    }
    pub fn publish_when_ready(&self) -> Result<()> {
        let c = client(&self.endpoint, Duration::from_millis(300))?;
        for _ in 0..10 {
            if get(&c, &self.endpoint, "/connections").is_ok() {
                return save(&self.state_path, Some(&self.endpoint));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        anyhow::bail!("diagnostics_owned_controller_unreachable")
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = save(&self.state_path, None);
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

pub fn sample(profile: &Path, logs: bool) -> Value {
    let result = (|| -> Result<Value> {
        let Some(state) = read_state(profile)? else {
            return Ok(base("not_enabled"));
        };
        let Some(ep) = state.endpoint else {
            return Ok(base("stopped"));
        };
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
