use crate::{config::Provider, subscription::Subscription};
use anyhow::{Context, Result, ensure};
use serde_yaml_ng::{Mapping, Value};
use std::{io::Read, time::Duration};

const MAX_BYTES: u64 = 2 * 1024 * 1024;
fn get<'a>(m: &'a Mapping, k: &str) -> Option<&'a Value> {
    m.get(Value::from(k))
}
fn set(m: &mut Mapping, k: &str, v: impl Into<Value>) {
    m.insert(Value::from(k), v.into());
}

pub fn load_nodes(s: &Provider) -> Result<(Vec<Value>, usize)> {
    load_with_metadata(s, &mut Subscription::default())
}

pub fn load_with_metadata(s: &Provider, meta: &mut Subscription) -> Result<(Vec<Value>, usize)> {
    if let Some(token) = &s.catalog {
        return sanitize_nodes(crate::vault::open(token)?);
    }
    let mut all = s.manual.clone();
    let input = if let Some(ref p) = s.subscription_file {
        Some(read_bounded(
            std::fs::File::open(p).context("无法打开本地订阅文件")?,
        )?)
    } else if let Some(key) = &s.subscription_env {
        ensure!(
            key.starts_with("SLYNE_SUBSCRIPTION_")
                && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'),
            "订阅环境变量应以 SLYNE_SUBSCRIPTION_ 开头"
        );
        let link = std::env::var(key).context("未提供代理商对应的订阅环境变量")?;
        Some(fetch_subscription(
            &link,
            s.bootstrap_proxy.as_deref(),
            meta,
        )?)
    } else {
        None
    };
    if let Some(bytes) = input {
        all.extend(crate::import::parse(&bytes, meta)?);
        meta.refreshed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs();
    }
    ensure!(
        !all.is_empty(),
        "没有节点。请填写 manual、subscription_file 或 subscription_env"
    );
    sanitize_nodes(all)
}

pub fn fetch_subscription(
    link: &str,
    via: Option<&str>,
    meta: &mut Subscription,
) -> Result<Vec<u8>> {
    let link = reqwest::Url::parse(link).map_err(|_| anyhow::anyhow!("订阅 URL 无效"))?;
    ensure!(
        link.scheme() == "https" && link.username().is_empty() && link.password().is_none(),
        "订阅必须使用 HTTPS，且不应带 URL 用户名或密码"
    );
    let mut builder = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("Clash.Meta Slyne/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .no_proxy()
        .referer(false)
        .redirect(reqwest::redirect::Policy::limited(3));
    if let Some(proxy) = via {
        builder = builder.proxy(
            reqwest::Proxy::all(proxy).map_err(|_| anyhow::anyhow!("订阅下载代理地址无效"))?,
        );
    }
    let response = builder
        .build()?
        .get(link)
        .send()
        .map_err(|e| e.without_url())
        .context("无法下载订阅")?;
    ensure!(
        response.status().is_success(),
        "订阅返回 HTTP {}；请使用直接返回节点配置的订阅链接",
        response.status()
    );
    meta.quota = response
        .headers()
        .get("subscription-userinfo")
        .and_then(|h| h.to_str().ok())
        .and_then(crate::clash::quota);
    read_bounded(response)
}

fn read_bounded(reader: impl Read) -> Result<Vec<u8>> {
    let mut b = Vec::new();
    reader
        .take(MAX_BYTES + 1)
        .read_to_end(&mut b)
        .context("读取订阅失败")?;
    ensure!((b.len() as u64) <= MAX_BYTES, "订阅超过 2 MiB");
    Ok(b)
}
pub fn sanitize_nodes(input: Vec<Value>) -> Result<(Vec<Value>, usize)> {
    ensure!(input.len() <= 512, "节点数量超过 512");
    let total = input.len();
    let mut safe = Vec::new();
    let mut labels = std::collections::HashSet::new();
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
            .and_then(|p| p.as_u64().or_else(|| p.as_str()?.parse().ok()))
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
        let required: &[&str] = match kind {
            "ss" | "ssr" => &["cipher", "password"],
            "vmess" | "vless" => &["uuid"],
            "trojan" | "hysteria2" => &["password"],
            "tuic" => &["uuid", "password"],
            _ => &[],
        };
        if required.iter().any(|k| {
            !get(src, k)
                .and_then(Value::as_str)
                .is_some_and(|v| !v.is_empty())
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
        let label = get(src, "name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|n| {
                !n.is_empty()
                    && !n.chars().any(char::is_control)
                    && n.chars().count() <= 160
                    && !n.contains("://")
            })
            .map(str::to_string)
            .unwrap_or_else(|| format!("Node-{:03}", safe.len() + 1));
        let mut name = label.clone();
        let mut n = 2;
        while !labels.insert(name.clone()) {
            name = format!("{label} ({n})");
            n += 1;
        }
        set(&mut node, "name", name);
        set(&mut node, "type", kind);
        set(&mut node, "server", host);
        set(&mut node, "port", port);
        safe.push(Value::Mapping(node));
    }
    ensure!(
        !safe.is_empty(),
        "没有可导入节点。请检查订阅地址、节点协议和认证字段"
    );
    let count = safe.len();
    Ok((safe, total - count))
}
