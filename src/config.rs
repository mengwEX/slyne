use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_yaml_ng::{Mapping, Value};
use std::{io::Read, path::PathBuf, time::Duration};

const MAX_BYTES: u64 = 2 * 1024 * 1024;
pub(crate) const PROXY_INGRESS_REVISION: &str = "proxy-ingress-v1";
pub(crate) const PROXY_INGRESS_TARGETS: [&str; 2] = ["DEV", "REJECT"];
const DEFAULT_PROXY: &[&str] = &[
    "github.com",
    "githubusercontent.com",
    "githubassets.com",
    "github.io",
    "openai.com",
    "chatgpt.com",
    "oaistatic.com",
    "oaiusercontent.com",
    "anthropic.com",
    "claude.ai",
    "huggingface.co",
    "hf.co",
    "crates.io",
    "rust-lang.org",
    "npmjs.org",
    "pypi.org",
    "pythonhosted.org",
    "google.com",
    "gstatic.com",
    "googleapis.com",
    "youtube.com",
    "ytimg.com",
    "discord.com",
    "discordapp.com",
    "wikipedia.org",
    "docker.com",
    "docker.io",
];
const DEFAULT_DIRECT: &[&str] = &[
    "cn",
    "bilibili.com",
    "baidu.com",
    "qq.com",
    "163.com",
    "126.com",
    "taobao.com",
    "tmall.com",
    "jd.com",
    "weibo.com",
    "zhihu.com",
    "douyin.com",
    "yuque.com",
    "aliyun.com",
    "alipay.com",
    "mi.com",
    "meituan.com",
    "deepseek.com",
];
const DEFAULT_GAME: &[&str] = &[
    "steam.exe",
    "steamwebhelper.exe",
    "EpicGamesLauncher.exe",
    "Battle.net.exe",
    "RiotClientServices.exe",
    "VALORANT-Win64-Shipping.exe",
    "CS2.exe",
    "League of Legends.exe",
    "LeagueClient.exe",
    "GenshinImpact.exe",
];

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub port: u16,
    pub core: PathBuf,
    pub subscription_file: Option<PathBuf>,
    pub bootstrap_proxy: Option<String>,
    pub select_node: usize,
    pub direct_apps: Vec<String>,
    pub proxy_apps: Vec<String>,
    pub selected_app_paths: Vec<String>,
    pub direct_domains: Vec<String>,
    pub proxy_domains: Vec<String>,
    pub foreign_geosite: bool,
    pub browser_profiles: std::collections::BTreeMap<String, crate::browser::Profile>,
    pub manual: Vec<Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            port: 17891,
            core: "mihomo".into(),
            subscription_file: None,
            bootstrap_proxy: None,
            select_node: 1,
            direct_apps: DEFAULT_GAME.iter().map(|s| s.to_string()).collect(),
            proxy_apps: vec!["codex.exe".into()],
            selected_app_paths: Vec::new(),
            direct_domains: Vec::new(),
            proxy_domains: Vec::new(),
            foreign_geosite: false,
            browser_profiles: Default::default(),
            manual: Vec::new(),
        }
    }
}

fn get<'a>(m: &'a Mapping, k: &str) -> Option<&'a Value> {
    m.get(Value::from(k))
}
fn set(m: &mut Mapping, k: &str, v: impl Into<Value>) {
    m.insert(Value::from(k), v.into());
}

pub fn load_nodes(s: &Settings) -> Result<(Vec<Value>, usize)> {
    load_nodes_inner(s, true)
}

pub fn load_nodes_for_proxy_ingress(s: &Settings) -> Result<(Vec<Value>, usize)> {
    load_nodes_inner(s, false)
}

fn load_nodes_inner(s: &Settings, allow_runtime_url: bool) -> Result<(Vec<Value>, usize)> {
    let mut all = s.manual.clone();
    let input = if let Some(ref p) = s.subscription_file {
        Some(read_bounded(
            std::fs::File::open(p).context("无法打开本地订阅文件")?,
        )?)
    } else if allow_runtime_url && let Ok(link) = std::env::var("RELAY_SUBSCRIPTION_URL") {
        Some(download_subscription(&link, s.bootstrap_proxy.as_deref())?)
    } else {
        None
    };
    if let Some(bytes) = input {
        all.extend(parse_subscription(&bytes)?);
    }
    ensure!(
        !all.is_empty(),
        "{}", if allow_runtime_url {
            "没有节点。配置 manual，或提供本地订阅文件 / RELAY_SUBSCRIPTION_URL"
        } else {
            "没有可用的本地节点或已导入来源"
        }
    );
    sanitize_nodes(all)
}

/// A per-request transport; no modification is made to the OS or other clients.
/// Do not follow redirects carrying signed query strings, or log a provider URL.
pub(crate) fn subscription_transport(bootstrap_proxy: Option<&str>) -> Result<reqwest::blocking::ClientBuilder> {
    let mut builder = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .connect_timeout(Duration::from_secs(8))
        .user_agent("Slyne")
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none());
    if let Some(proxy) = bootstrap_proxy {
        builder = builder.proxy(reqwest::Proxy::all(proxy).map_err(|_| anyhow::anyhow!("invalid_source_download_proxy"))?);
    }
    Ok(builder)
}
pub(crate) struct ProviderResponse {
    pub bytes: Vec<u8>,
    pub allowance: crate::allowance::Report,
}
pub(crate) fn fetch_provider(client: &reqwest::blocking::Client, url: &str) -> Result<ProviderResponse> {
    ensure!(url.len() <= 8192 && !url.chars().any(char::is_control), "invalid_provider_url");
    let url = reqwest::Url::parse(url).map_err(|_| anyhow::anyhow!("invalid_provider_url"))?;
    ensure!(url.scheme() == "https" && url.has_host() && url.username().is_empty()
        && url.password().is_none() && url.fragment().is_none(), "source_requires_https_without_userinfo_or_fragment");
    let response = client.get(url).send().map_err(|_| anyhow::anyhow!("provider_request_failed"))?;
    ensure!(response.status().is_success(), "provider_http_error_{}", response.status().as_u16());
    ensure!(response.content_length().is_none_or(|n| n <= MAX_BYTES), "provider_body_too_large");
    let allowance = crate::allowance::from_response(response.headers());
    let bytes = read_bounded(response).map_err(|_| anyhow::anyhow!("provider_body_unreadable_or_too_large"))?;
    Ok(ProviderResponse { bytes, allowance })
}
pub fn download_subscription(link: &str, bootstrap_proxy: Option<&str>) -> Result<Vec<u8>> {
    let client = subscription_transport(bootstrap_proxy)?.build().map_err(|_| anyhow::anyhow!("provider_transport_unavailable"))?;
    Ok(fetch_provider(&client, link)?.bytes)
}

pub fn read_bounded(reader: impl Read) -> Result<Vec<u8>> {
    let mut b = Vec::new();
    reader
        .take(MAX_BYTES + 1)
        .read_to_end(&mut b)
        .context("读取订阅失败")?;
    ensure!((b.len() as u64) <= MAX_BYTES, "订阅超过 2 MiB");
    Ok(b)
}
pub fn parse_subscription(input: &[u8]) -> Result<Vec<Value>> {
    let v: Value = serde_yaml_ng::from_slice(input)
        .map_err(|_| anyhow::anyhow!("响应不是可解析的节点配置（也可能是登录或错误页面）"))?;
    match v.get("proxies").and_then(Value::as_sequence) {
        Some(nodes) => {
            ensure!(nodes.len() <= 512, "订阅节点数量超过 512");
            Ok(nodes.clone())
        }
        None => {
            bail!("订阅必须包含顶层 proxies: 列表；仅有 proxy-providers、Base64 或二维码暂不支持")
        }
    }
}
pub fn sanitize_nodes(input: Vec<Value>) -> Result<(Vec<Value>, usize)> {
    ensure!(input.len() <= 512, "节点数量超过 512");
    let total = input.len();
    let mut safe = Vec::new();
    for entry in input {
        let Some(src) = entry.as_mapping() else {
            continue;
        };
        let Some(kind) = get(src, "type").and_then(Value::as_str) else {
            continue;
        };
        if !matches!(
            kind,
            "ss" | "ssr" | "vmess" | "vless" | "trojan" | "hysteria2" | "tuic" | "http" | "socks5"
        ) {
            continue;
        }
        let Some(host) = get(src, "server").and_then(Value::as_str) else {
            continue;
        };
        if host.is_empty()
            || host.len() > 253
            || host
                .chars()
                .any(|c| !(c.is_ascii_alphanumeric() || ".-:".contains(c)))
        {
            continue;
        }
        let Some(port) = get(src, "port")
            .and_then(Value::as_u64)
            .filter(|&p| (1..=65535).contains(&p))
        else {
            continue;
        };
        if get(src, "plugin").is_some_and(|p| {
            !matches!(
                p.as_str(),
                Some("obfs" | "v2ray-plugin" | "shadow-tls" | "restls")
            )
        }) {
            continue;
        }
        let mut node = Mapping::new();
        for key in [
            "cipher",
            "password",
            "uuid",
            "alterId",
            "username",
            "udp",
            "tls",
            "sni",
            "servername",
            "skip-cert-verify",
            "network",
            "flow",
            "alpn",
            "client-fingerprint",
            "fingerprint",
            "plugin",
            "plugin-opts",
            "ws-opts",
            "grpc-opts",
            "reality-opts",
            "obfs",
            "obfs-param",
            "obfs-password",
            "protocol",
            "protocol-param",
            "congestion-controller",
            "udp-relay-mode",
            "packet-encoding",
            "up",
            "down",
            "ip-version",
            "tfo",
        ] {
            if let Some(v) = get(src, key) {
                set(&mut node, key, v.clone());
            }
        }
        // Never import disabled verification, external listeners, DNS, routes, or remote policy.
        set(&mut node, "skip-cert-verify", false);
        set(&mut node, "name", format!("Node-{:03}", safe.len() + 1));
        set(&mut node, "type", kind);
        set(&mut node, "server", host);
        set(&mut node, "port", port);
        safe.push(Value::Mapping(node));
    }
    ensure!(!safe.is_empty(), "没有识别到受支持的代理节点");
    let count = safe.len();
    Ok((safe, total - count))
}

pub fn rules(s: &Settings, tun: bool) -> Result<Vec<String>> {
    let mut out = vec![
        "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve".into(),
        "IP-CIDR,10.0.0.0/8,DIRECT,no-resolve".into(),
        "IP-CIDR,172.16.0.0/12,DIRECT,no-resolve".into(),
        "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve".into(),
        "IP-CIDR,169.254.0.0/16,DIRECT,no-resolve".into(),
        "IP-CIDR6,::1/128,DIRECT,no-resolve".into(),
        "IP-CIDR6,fc00::/7,DIRECT,no-resolve".into(),
        "IP-CIDR6,fe80::/10,DIRECT,no-resolve".into(),
    ];
    let app = |n: &str| -> Result<()> {
        ensure!(
            !n.is_empty()
                && n.len() <= 200
                && n.chars()
                    .all(|c| c.is_ascii_alphanumeric() || " ._-()+".contains(c)),
            "应用规则只接受可执行文件名（如 codex.exe），不能写路径或逗号"
        );
        Ok(())
    };
    for n in s.direct_apps.iter().chain(&s.proxy_apps) {
        app(n)?;
    }
    if tun {
        for n in &s.direct_apps {
            out.push(format!("PROCESS-NAME,{n},DIRECT"));
        }
    }
    for (domains, target) in [
        (s.direct_domains.as_slice(), "DIRECT"),
        (s.proxy_domains.as_slice(), "DEV"),
    ] {
        for d in domains {
            ensure!(
                valid_domain(d),
                "域名规则只接受域名后缀，不接受 URL、通配符、逗号或空格"
            );
            out.push(format!(
                "DOMAIN-SUFFIX,{},{}",
                d.to_ascii_lowercase(),
                target
            ));
        }
    }
    for d in DEFAULT_DIRECT {
        out.push(format!("DOMAIN-SUFFIX,{d},DIRECT"));
    }
    if s.foreign_geosite {
        out.push("GEOSITE,cn,DIRECT".into());
    }
    if tun {
        for n in &s.proxy_apps {
            out.push(format!("PROCESS-NAME,{n},DEV"));
        }
    }
    for d in DEFAULT_PROXY {
        out.push(format!("DOMAIN-SUFFIX,{d},DEV"));
    }
    if s.foreign_geosite {
        out.push("GEOSITE,geolocation-!cn,DEV".into());
    }
    out.push("MATCH,DIRECT".into());
    Ok(out)
}
pub(crate) fn valid_domain(d: &str) -> bool {
    d.len() <= 253
        && d.split('.').all(|p| {
            !p.is_empty()
                && p.len() <= 63
                && !p.starts_with('-')
                && !p.ends_with('-')
                && p.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}
pub fn generate(s: &Settings, nodes: Vec<Value>, tun: bool) -> Result<String> {
    generate_for_browser(s, nodes, tun, None)
}
pub fn generate_for_browser(s: &Settings, nodes: Vec<Value>, tun: bool, profile: Option<&crate::browser::Profile>) -> Result<String> {
    ensure!(!tun || profile.is_none(), "browser profiles cannot run in TUN mode");
    generate_with_policy(s, nodes, tun, profile, false)
}

/// Separate explicit ingress, never the general listener's destination-policy table.
pub fn generate_for_proxy_ingress(s: &Settings, nodes: Vec<Value>) -> Result<String> {
    generate_with_policy(s, nodes, false, None, true)
}

fn generate_with_policy(s: &Settings, mut nodes: Vec<Value>, tun: bool,
                        profile: Option<&crate::browser::Profile>, proxy_only: bool) -> Result<String> {
    ensure!(s.port >= 1024, "端口必须在 1024 到 65535 之间");
    ensure!(
        (1..=nodes.len()).contains(&s.select_node),
        "select_node 超出可用节点数"
    );
    nodes.rotate_left(s.select_node - 1);
    if proxy_only {
        // The persisted source store is input too. Strip unauthorized fields and
        // force the internal Node-001 identity; never accept a built-in adapter.
        nodes = sanitize_nodes(vec![nodes.remove(0)])?.0;
    }
    let names: Vec<Value> = nodes.iter().map(|n| n["name"].clone()).collect();
    let mut cfg = Mapping::new();
    set(&mut cfg, "mixed-port", s.port);
    set(&mut cfg, "allow-lan", false);
    set(&mut cfg, "bind-address", "127.0.0.1");
    set(&mut cfg, "mode", "rule");
    set(&mut cfg, "log-level", "warning");
    set(
        &mut cfg,
        "find-process-mode",
        if tun { "strict" } else { "off" },
    );
    set(&mut cfg, "geo-auto-update", false);
    if s.foreign_geosite && !proxy_only {
        set(&mut cfg, "geodata-mode", true);
    }
    set(&mut cfg, "proxies", Value::Sequence(nodes));
    let group = serde_yaml_ng::from_str("name: DEV\ntype: select\n")?;
    let Value::Mapping(mut group) = group else {
        unreachable!()
    };
    set(&mut group, "proxies", Value::Sequence(names));
    if proxy_only {
        set(&mut group, "empty-fallback", "REJECT");
        set(&mut cfg, "profile", serde_yaml_ng::from_str::<Value>("store-selected: false\n")?);
    }
    set(
        &mut cfg,
        "proxy-groups",
        Value::Sequence(vec![Value::Mapping(group)]),
    );
    set(
        &mut cfg,
        "rules",
        Value::Sequence(
            if proxy_only {
                // Mihomo v1.19.35 continues to the next rule when the selected
                // adapter cannot carry UDP; ending at DEV alone reverts to DIRECT.
                PROXY_INGRESS_TARGETS.iter().map(|name| format!("MATCH,{name}")).collect()
            } else {
                match profile { Some(p) => p.engine_rules()?, None => rules(s, tun)? }
            }.into_iter().map(Value::from).collect()
        ),
    );
    if tun {
        set(
            &mut cfg,
            "sniffer",
            serde_yaml_ng::from_str::<Value>(
                "enable: true\nparse-pure-ip: true\nforce-dns-mapping: true\noverride-destination: false\nsniff:\n  HTTP: {ports: [80, 8080]}\n  TLS: {ports: [443]}\n  QUIC: {ports: [443]}\n",
            )?,
        );
        set(
            &mut cfg,
            "tun",
            serde_yaml_ng::from_str::<Value>(
                "enable: true\nstack: system\nauto-route: true\nauto-detect-interface: true\nstrict-route: false\n",
            )?,
        );
        // No system-proxy/registry writes and no DNS hijack in the opt-in profile.
    }
    Ok(serde_yaml_ng::to_string(&cfg)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    const FIXTURE:&[u8]=b"
mixed-port: 7890
allow-lan: true
external-controller: 0.0.0.0:9090
rules: ['MATCH,REJECT']
proxies:
  - {name: Test, type: ss, server: example.invalid, port: 443, cipher: aes-128-gcm, password: demo, skip-cert-verify: true, dialer-proxy: No}
  - {name: Unsupported, type: custom, server: example.invalid, port: 1}
";
    #[test]
    fn imports_only_supported_nodes_and_keeps_listener_local() {
        let (nodes, skipped) = sanitize_nodes(parse_subscription(FIXTURE).unwrap()).unwrap();
        assert_eq!(skipped, 1);
        let cfg: Value =
            serde_yaml_ng::from_str(&generate(&Settings::default(), nodes, false).unwrap())
                .unwrap();
        assert_eq!(cfg["mixed-port"].as_u64(), Some(17891));
        assert_eq!(cfg["allow-lan"].as_bool(), Some(false));
        assert_eq!(cfg["bind-address"].as_str(), Some("127.0.0.1"));
        assert!(cfg.get("external-controller").is_none() && cfg.get("tun").is_none());
        assert!(cfg["proxies"][0].get("dialer-proxy").is_none());
        assert_eq!(cfg["proxies"][0]["skip-cert-verify"].as_bool(), Some(false));
        assert_eq!(
            cfg["rules"].as_sequence().unwrap().last().unwrap().as_str(),
            Some("MATCH,DIRECT")
        );
    }
    #[test]
    fn proxy_ingress_never_adds_direct_rules_or_alternative_exits() {
        let nodes = parse_subscription(b"proxies: [{type: socks5, server: 127.0.0.1, port: 7001}, {type: socks5, server: 127.0.0.1, port: 7002}]").unwrap();
        let (nodes, _) = sanitize_nodes(nodes).unwrap();
        let s = Settings { select_node: 2, foreign_geosite: true, ..Settings::default() };
        let config: Value = serde_yaml_ng::from_str(&generate_for_proxy_ingress(&s, nodes).unwrap()).unwrap();
        assert_eq!(config["rules"], serde_yaml_ng::from_str::<Value>("['MATCH,DEV', 'MATCH,REJECT']").unwrap());
        assert_eq!(config["proxies"].as_sequence().unwrap().len(), 1);
        assert_eq!(config["proxies"][0]["port"].as_u64(), Some(7002));
        assert_eq!(config["proxy-groups"][0]["empty-fallback"].as_str(), Some("REJECT"));
        assert_eq!(config["profile"]["store-selected"].as_bool(), Some(false));
        assert_eq!(config["bind-address"].as_str(), Some("127.0.0.1"));
        assert_eq!(config["allow-lan"].as_bool(), Some(false));
        assert!(config.get("tun").is_none());
        assert!(config.get("geodata-mode").is_none());
        let invalid: Value = serde_yaml_ng::from_str("{name: DIRECT, type: direct}").unwrap();
        assert!(generate_for_proxy_ingress(&Settings::default(), vec![invalid]).is_err());
    }
    #[test]
    fn direct_games_and_domestic_rules_precede_dev_app_and_default_is_direct() {
        let s = Settings::default();
        let rules = rules(&s, true).unwrap();
        let pos = |x: &str| rules.iter().position(|r| r == x).unwrap();
        assert!(pos("PROCESS-NAME,steam.exe,DIRECT") < pos("PROCESS-NAME,codex.exe,DEV"));
        assert!(pos("DOMAIN-SUFFIX,qq.com,DIRECT") < pos("PROCESS-NAME,codex.exe,DEV"));
        assert!(pos("PROCESS-NAME,codex.exe,DEV") < pos("MATCH,DIRECT"));
        assert!(
            !super::rules(&s, false)
                .unwrap()
                .iter()
                .any(|x| x.starts_with("PROCESS-NAME"))
        );
    }
    #[test]
    fn rejects_subscription_format_and_rule_injection() {
        assert!(parse_subscription(b"proxy-providers: {}").is_err());
        assert!(parse_subscription(b"<html>login</html>").is_err());
        let s = Settings {
            proxy_domains: vec!["foo.com,REJECT".into()],
            ..Settings::default()
        };
        assert!(rules(&s, false).is_err());
        let s = Settings {
            direct_apps: vec!["cmd.exe,DIRECT".into()],
            ..Settings::default()
        };
        assert!(rules(&s, true).is_err());
    }
    #[test]
    fn picks_requested_node_without_a_probe_or_direct_fallback() {
        let (nodes, _) = sanitize_nodes(parse_subscription(FIXTURE).unwrap()).unwrap();
        let mut second = nodes[0].clone();
        second["name"] = Value::from("Node-002");
        let s = Settings {
            select_node: 2,
            ..Settings::default()
        };
        let config: Value =
            serde_yaml_ng::from_str(&generate(&s, vec![nodes[0].clone(), second], false).unwrap())
                .unwrap();
        assert_eq!(config["proxy-groups"][0]["type"].as_str(), Some("select"));
        assert_eq!(
            config["proxy-groups"][0]["proxies"][0].as_str(),
            Some("Node-002")
        );
        assert_eq!(
            config["proxy-groups"][0]["proxies"]
                .as_sequence()
                .unwrap()
                .len(),
            2
        );
    }
}
