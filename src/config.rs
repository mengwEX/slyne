use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_yaml_ng::Value;
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
};

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub independent: bool,
    pub port: u16,
    pub core: PathBuf,
    pub proxifyre: PathBuf,
    pub providers: Vec<Provider>,
    pub apps: Vec<App>,
    pub rule_sets: Vec<RuleSet>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            independent: false,
            port: 17891,
            core: "mihomo".into(),
            proxifyre: "ProxiFyre.exe".into(),
            providers: Vec::new(),
            apps: Vec::new(),
            rule_sets: Vec::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provider {
    pub name: String,
    pub subscription_file: Option<PathBuf>,
    pub subscription_env: Option<String>,
    pub catalog: Option<String>,
    pub bootstrap_proxy: Option<String>,
    #[serde(default = "first")]
    pub select_node: usize,
    #[serde(default)]
    pub manual: Vec<Value>,
}
fn first() -> usize {
    1
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub provider: String,
    pub node: Option<String>,
    #[serde(default = "enabled")]
    pub include_children: bool,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub members: Vec<String>,
    pub wsl_distribution: Option<String>,
    #[serde(default = "enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub rule_set: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSet {
    pub name: String,
    #[serde(default)]
    pub fallback: Target,
    #[serde(default)]
    pub imported: Option<crate::subscription::ClashRules>,
    #[serde(default)]
    pub direct: Vec<String>,
    #[serde(default)]
    pub proxy: Vec<String>,
}
fn enabled() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    #[default]
    Proxy,
    Direct,
    Reject,
}
impl Target {
    fn action(self) -> &'static str {
        match self {
            Self::Proxy => "SLYNE",
            Self::Direct => "DIRECT",
            Self::Reject => "REJECT",
        }
    }
}

// Use whole-path patterns. A plain drive path is a substring in ProxiFyre.
// The leading ** matches zero folders before the drive component.
fn pattern(path: &str) -> Result<String> {
    #[cfg(unix)]
    if path.starts_with('/') {
        ensure!(
            path.len() > 1 && !path.chars().any(char::is_control),
            "请使用应用的绝对路径"
        );
        return Ok(path.to_string());
    }
    let path = path.replace('/', "\\");
    let b = path.as_bytes();
    ensure!(
        b.len() > 3
            && b[0].is_ascii_alphabetic()
            && &b[1..3] == b":\\"
            && path[3..].split('\\').all(|s| !s.is_empty()
                && !s.ends_with(['.', ' '])
                && !s
                    .chars()
                    .any(|c| c.is_control() || r#"*?:"<>|"#.contains(c))),
        "请选择本机 EXE 的完整路径，不能使用通配符或相对路径"
    );
    let name = path.rsplit('\\').next().unwrap().to_lowercase();
    ensure!(name.len() > 4 && name.ends_with(".exe"), "请选择 .exe 文件");
    ensure!(
        !matches!(
            name.as_str(),
            "slyne.exe" | "slyne.desktop.exe" | "proxifyre.exe" | "svchost.exe" | "dllhost.exe"
        ) && !name.starts_with("mihomo"),
        "不能选择代理内核、共享系统服务或 Slyne 本身"
    );
    Ok(format!("**\\{path}"))
}

fn domain(s: &str) -> Result<String> {
    let s = s.trim().to_ascii_lowercase();
    ensure!(
        s.len() <= 253
            && s.parse::<std::net::IpAddr>().is_err()
            && s.split('.').all(|p| {
                !p.is_empty()
                    && p.len() <= 63
                    && !p.starts_with('-')
                    && !p.ends_with('-')
                    && p.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            }),
        "请输入域名后缀，如 example.com。不要包含 URL、IP、通配符或端口"
    );
    Ok(s)
}

impl RuleSet {
    fn rules(&self) -> Result<Vec<String>> {
        let mut out = vec![];

        let mut domains = BTreeMap::new();
        for (list, target) in [(&self.proxy, Target::Proxy), (&self.direct, Target::Direct)] {
            for suffix in list {
                let key = domain(suffix)?;
                if let Some(previous) = domains.insert(key, target) {
                    ensure!(previous == target, "同一个域名不能同时指定直连和代理");
                }
            }
        }
        let mut sorted: Vec<_> = domains.into_iter().collect();
        sorted.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
        for (suffix, target) in sorted {
            out.push(format!("DOMAIN-SUFFIX,{suffix},{}", target.action()));
        }
        if let Some(data) = &self.imported {
            for item in &data.entries {
                let (_, _, _, _) = crate::clash::checked(item, data.feeds.len())
                    .context("订阅规则无效，请刷新对应的代理商")?;
                out.push(item.clone());
            }
        }
        out.push(format!("MATCH,{}", self.fallback.action()));
        out.push("MATCH,REJECT".into());
        Ok(out)
    }
}

#[derive(Debug)]
pub struct Route {
    slot: usize,
    pub include_children: bool,
    pub provider: usize,
    pub node: Option<String>,
    pub port: u16,
    pub apps: Vec<String>,
    pub saved_targets: Vec<String>,
    pub wsl_scope: Option<String>,
    patterns: Vec<String>,
    rules: Vec<String>,
    set_index: Option<usize>,
}

fn udp_capable(node: &Value) -> bool {
    node["type"] != "http"
        && node["udp"].as_bool() != Some(false)
        && (node["type"] != "socks5" || node["udp"].as_bool() == Some(true))
}

impl Route {
    pub fn filter_targets(&self) -> usize {
        self.patterns.len()
    }
}

#[derive(Debug)]
pub struct Plan(pub Vec<Route>);

impl Plan {
    #[cfg(windows)]
    pub fn loopback(port: u16, node: Option<String>) -> Self {
        Self(vec![Route {
            slot: 0,
            include_children: false,
            provider: 0,
            node,
            port,
            apps: vec![],
            saved_targets: vec![],
            wsl_scope: None,
            patterns: vec![],
            rules: vec!["MATCH,SLYNE".into(), "MATCH,REJECT".into()],
            set_index: None,
        }])
    }
    pub fn compile(s: &Settings) -> Result<Self> {
        ensure!(s.port >= 1024, "起始端口必须在 1024 到 65535 之间");
        let mut routes: Vec<Route> = vec![];
        let mut seen = HashSet::new();
        let mut sets = BTreeMap::new();
        for set in &s.rule_sets {
            ensure!(
                !set.name.trim().is_empty()
                    && set.name.trim() == set.name
                    && set.name.chars().count() <= 48
                    && !set.name.chars().any(char::is_control)
                    && set.name != "应用全局",
                "规则集名称无效"
            );
            ensure!(
                sets.insert(set.name.to_lowercase(), set.rules()?).is_none(),
                "规则集名称重复"
            );
        }
        let mut providers = BTreeMap::new();
        for (i, exit) in s.providers.iter().enumerate() {
            ensure!(
                !exit.name.is_empty()
                    && exit.name.trim() == exit.name
                    && exit.name.chars().count() <= 48
                    && !exit.name.chars().any(char::is_control)
                    && providers.insert(exit.name.to_lowercase(), i).is_none(),
                "代理商名称无效或重复"
            );
        }
        for (slot, app) in s.apps.iter().enumerate() {
            let provider = *providers
                .get(&app.provider.to_lowercase())
                .context("应用引用的代理商不存在")?;
            let rules = match &app.rule_set {
                Some(name) => sets
                    .get(&name.to_lowercase())
                    .ok_or_else(|| anyhow::anyhow!("应用引用的规则集不存在"))?
                    .clone(),
                None => vec!["MATCH,SLYNE".into(), "MATCH,REJECT".into()],
            };
            if !app.enabled {
                continue;
            }

            let (names, patterns) = if let Some(distro) = &app.wsl_distribution {
                ensure!(
                    app.path.is_empty() && app.members.is_empty() && valid_wsl_name(distro),
                    "WSL 发行版名称无效，或混入了 Windows 可执行文件"
                );
                let name = wsl_target(distro);
                ensure!(
                    seen.insert("wsl:vm".into()),
                    "Windows 只能识别一个 WSL 虚拟机，请仅启用一条 WSL 规则"
                );
                (vec![name], vec!["SLYNE:WSL".to_string()])
            } else {
                let mut names = Vec::new();
                let mut patterns = Vec::new();
                let mut group = HashSet::new();
                for entry in std::iter::once(&app.path).chain(&app.members) {
                    #[cfg(windows)]
                    ensure!(!crate::wsl::launcher(entry), "请选择应用列表中的 WSL");
                    pattern(entry)?;
                    for path in crate::targets::resolve(entry)
                        .with_context(|| format!("无法定位应用 {entry}"))?
                    {
                        let pat = pattern(&path)?;
                        let key = if pat.starts_with('/') {
                            pat.clone()
                        } else {
                            pat.to_lowercase()
                        };
                        if !group.insert(key.clone()) {
                            continue;
                        }
                        ensure!(seen.insert(key), "同一可执行文件不能启用在多个应用组中");
                        ensure!(
                            [s.core.as_os_str(), s.proxifyre.as_os_str()]
                                .iter()
                                .all(|exe| {
                                    !path.replace('/', "\\").eq_ignore_ascii_case(
                                        &exe.to_string_lossy().replace('/', "\\"),
                                    )
                                }),
                            "不能将代理内核加入接管列表"
                        );
                        names.push(path);
                        patterns.push(pat);
                    }
                }
                (names, patterns)
            };
            let set_index = app.rule_set.as_ref().and_then(|name| {
                s.rule_sets
                    .iter()
                    .position(|v| v.name.eq_ignore_ascii_case(name))
            });
            let capture = !patterns.is_empty();
            let include_children =
                capture && app.wsl_distribution.is_none() && app.include_children;
            let index = routes
                .iter()
                .position(|r| {
                    !s.independent
                        && (r.filter_targets() > 0) == capture
                        && r.wsl_scope == app.wsl_distribution
                        && r.include_children == include_children
                        && r.provider == provider
                        && r.node == app.node
                        && r.set_index == set_index
                        && r.rules == rules
                })
                .unwrap_or(routes.len());
            if index == routes.len() {
                let Some(port) = s.port.checked_add(u16::try_from(index)?) else {
                    bail!("端口不足，请降低起始端口");
                };
                routes.push(Route {
                    slot,
                    include_children,
                    port,
                    provider,
                    node: app.node.clone(),
                    apps: vec![],
                    saved_targets: vec![],
                    wsl_scope: app.wsl_distribution.clone(),
                    patterns: vec![],
                    set_index,
                    rules,
                });
            }
            routes[index].apps.extend(names);
            routes[index].patterns.extend(patterns);
            routes[index].saved_targets.push(
                app.wsl_distribution
                    .as_deref()
                    .map_or_else(|| app.path.clone(), wsl_target),
            );
        }
        ensure!(!routes.is_empty(), "请先添加并启用至少一个应用");
        Ok(Self(routes))
    }

    pub fn port_for(&self, path: &str) -> Result<u16> {
        let keys = crate::targets::resolve(path)?
            .iter()
            .map(|p| pattern(p))
            .collect::<Result<Vec<_>>>()?;
        self.0
            .iter()
            .find(|r| {
                r.patterns.iter().any(|p| {
                    keys.iter().any(|key| {
                        if p.starts_with('/') {
                            p == key
                        } else {
                            p.to_lowercase() == key.to_lowercase()
                        }
                    })
                })
            })
            .map(|r| r.port)
            .ok_or_else(|| anyhow::anyhow!("该应用没有启用"))
    }

    pub fn requires_filter(&self) -> bool {
        self.0.iter().any(|r| r.filter_targets() > 0)
    }

    pub fn redirector(&self) -> serde_json::Value {
        let proxies: Vec<_> = self
            .0
            .iter()
            .filter(|r| r.filter_targets() > 0)
            .map(|r| {
                serde_json::json!({
                    "appNames":r.patterns, "socks5ProxyEndpoint":format!("127.0.0.1:{}", r.port),
                    "supportedProtocols":["TCP","UDP"], "supportedAddressFamilies":["IPv4","IPv6"],
                    "includeChildren":r.include_children
                })
            })
            .collect();
        serde_json::json!({"logLevel":"Info","bypassLan":false,"proxies":proxies,"excludes":["**\\slyne.exe","**\\Slyne.Desktop.exe","**\\mihomo*.exe","**\\ProxiFyre.exe"],
            "dns":{"mode":"Direct"}})
    }

    // Reuse an existing global route. A domain policy may send GitHub or the
    // subscription host direct, so use a separate loopback listener in that case.
    pub fn desktop_port(&self) -> Result<u16> {
        if let Some(r) = self
            .0
            .iter()
            .find(|r| r.rules.first().is_some_and(|v| v == "MATCH,SLYNE"))
        {
            return Ok(r.port);
        }
        self.0
            .last()
            .and_then(|r| r.port.checked_add(1))
            .context("请降低起始端口，给 Slyne 保留一个本地端口")
    }

    pub fn mihomo(
        &self,
        s: &Settings,
        local: bool,
        desktop: Option<u16>,
        live: bool,
    ) -> Result<(String, usize, usize)> {
        let mut groups = Vec::new();
        let mut catalogs = BTreeMap::new();
        let mut selected = BTreeMap::new();
        let mut targets = Vec::new();
        let mut skipped = 0;
        for r in &self.0 {
            let provider = &s.providers[r.provider];
            let nodes = match catalogs.entry(r.provider) {
                std::collections::btree_map::Entry::Occupied(v) => v.into_mut(),
                std::collections::btree_map::Entry::Vacant(v) => {
                    let (list, n) = crate::nodes::load_nodes(provider)
                        .with_context(|| format!("无法载入代理商「{}」", provider.name))?;
                    skipped += n;
                    v.insert(list)
                }
            };
            let pos = if let Some(name) = &r.node {
                nodes
                    .iter()
                    .position(|v| v["name"].as_str() == Some(name))
                    .context("已选择的节点不在当前订阅中，请重新指定")?
            } else {
                provider
                    .select_node
                    .checked_sub(1)
                    .context("节点序号从 1 开始")?
            };
            let mut node = nodes.get(pos).context("节点序号超出可用节点范围")?.clone();
            let target = format!("provider-{}-{pos}", r.provider);
            if live && s.independent && nodes.len() > 1 {
                let group = format!("route-{}", r.slot);
                let mut members = vec![target.clone()];
                for (idx, candidate) in nodes.iter().enumerate() {
                    if idx == pos || (!local && r.filter_targets() > 0 && !udp_capable(candidate)) {
                        continue;
                    }
                    if matches!(
                        candidate["server"].as_str(),
                        Some("127.0.0.1" | "localhost" | "::1")
                    ) && (self
                        .0
                        .iter()
                        .any(|v| Some(v.port as u64) == candidate["port"].as_u64())
                        || desktop
                            .is_some_and(|port| Some(port as u64) == candidate["port"].as_u64()))
                    {
                        continue;
                    }
                    let name = format!("provider-{}-{idx}", r.provider);
                    selected.entry(name.clone()).or_insert_with(|| {
                        let mut proxy = candidate.clone();
                        proxy["name"] = Value::from(name.clone());
                        proxy
                    });
                    members.push(name);
                }
                groups.push(
                    serde_json::json!({"name":group,"type":"select","proxies":members,"lazy":true}),
                );
                targets.push(group);
            } else {
                targets.push(target.clone());
            }
            node["name"] = Value::from(target.clone());
            if !local && r.filter_targets() > 0 {
                ensure!(
                    udp_capable(&node),
                    "自动接管需要支持 UDP 的节点。请更换节点或使用轻量模式"
                );
            }
            if selected.contains_key(&target) {
                continue;
            }
            if matches!(
                node["server"].as_str(),
                Some("127.0.0.1" | "localhost" | "::1")
            ) {
                ensure!(
                    !self
                        .0
                        .iter()
                        .any(|r| Some(u64::from(r.port)) == node["port"].as_u64())
                        && !desktop
                            .is_some_and(|port| Some(u64::from(port)) == node["port"].as_u64()),
                    "上游节点与本地监听端口冲突"
                );
            }
            selected.insert(target, node);
        }
        let count = selected.len();
        let mut sub = BTreeMap::new();
        let mut listeners = vec![];
        if let Some(port) = desktop.filter(|p| !self.0.iter().any(|r| r.port == *p)) {
            listeners.push(serde_json::json!({
                "type":"http", "listen":"127.0.0.1", "port":port, "name":"desktop", "rule":"desktop"
            }));
            sub.insert("desktop".to_string(), vec![format!("MATCH,{}", targets[0])]);
        }
        let mut feeds = BTreeMap::new();
        // Transparent capture receives destination IPs, even when DNS gave an
        // unusable address. Use the public hostname for upstream resolution.
        let mut sniff = !local;
        for (r, target) in self.0.iter().zip(targets) {
            let name = format!("app-{}", r.port);
            listeners.push(serde_json::json!({
                "type":"mixed","name":name,"port":r.port,"listen":"127.0.0.1",
                "udp":true,"rule":name
            }));
            let mut rules = vec![];
            let imported = r.set_index.and_then(|i| s.rule_sets[i].imported.as_ref());
            for line in &r.rules {
                let mut text = line.clone();
                if let Some(parts) = line.strip_prefix("RULE-SET,") {
                    let (idx, suffix) = parts.split_once(',').context("订阅规则无效")?;
                    let feed = imported
                        .and_then(|m| m.feeds.get(idx.parse::<usize>().ok()?))
                        .context("缺少规则来源")?;
                    let id = format!("rules-{}-{idx}", r.port);
                    if !feeds.contains_key(&id) {
                        let url = crate::vault::open_text(&feed.sealed_url)?;
                        ensure!(
                            crate::clash::feed_url(&url).is_some()
                                && matches!(
                                    feed.behavior.as_str(),
                                    "classical" | "ipcidr" | "domain"
                                )
                                && matches!(feed.format.as_str(), "yaml" | "text" | "mrs"),
                            "订阅规则来源无效"
                        );
                        feeds.insert(id.clone(),serde_json::json!({
                            "type":"http","format":feed.format,"behavior":feed.behavior,
                            "url":url,"path":format!("./{id}.data"),"interval":86400,"proxy":target
                        }));
                        sniff |= feed.behavior != "ipcidr";
                    }
                    text = format!("RULE-SET,{id},{suffix}");
                }
                let (base, flag) = text
                    .strip_suffix(",no-resolve")
                    .map_or((text.as_str(), ""), |v| (v, ",no-resolve"));
                if let Some(prefix) = base.strip_suffix(",SLYNE") {
                    rules.push(format!("{prefix},{target}{flag}"));
                    if prefix != "MATCH" {
                        rules.push(format!("{prefix},REJECT{flag}"));
                    }
                } else {
                    rules.push(text);
                }
            }
            sub.insert(name, rules);
            sniff |= r
                .rules
                .iter()
                .any(|v| v.starts_with("DOMAIN-") || v.starts_with("DOMAIN,"));
        }
        let mut cfg = serde_json::json!({
            "mode":"rule", "allow-lan":false, "bind-address":"127.0.0.1",
            "find-process-mode":"off", "geo-auto-update":false, "log-level":"silent",
            "ipv6":true, "listeners":listeners, "sub-rules":sub, "rules":["MATCH,REJECT"],
            "proxies":selected.into_values().collect::<Vec<_>>()
        });
        if !groups.is_empty() {
            cfg["proxy-groups"] = serde_json::Value::Array(groups);
        }
        if !feeds.is_empty() {
            cfg["rule-providers"] = serde_json::to_value(feeds)?;
        }
        if sniff {
            cfg["sniffer"] = serde_json::json!({
                "enable":true, "parse-pure-ip":true, "override-destination":!local,
                "skip-dst-address":["127.0.0.0/8","10.0.0.0/8","172.16.0.0/12","192.168.0.0/16","169.254.0.0/16","100.64.0.0/10","::1/128","fc00::/7","fe80::/10"],
                "sniff":{"HTTP":{"ports":[80,8080]},"TLS":{"ports":[443,8443]},"QUIC":{"ports":[443]}}
            });
        }
        Ok((serde_yaml_ng::to_string(&cfg)?, count, skipped))
    }
}

#[cfg(windows)]
pub use crate::wsl::valid_name as valid_wsl_name;

#[cfg(not(windows))]
pub fn valid_wsl_name(distro: &str) -> bool {
    !distro.is_empty()
        && distro.len() <= 128
        && distro.trim() == distro
        && !distro.starts_with('-')
        && !distro.chars().any(char::is_control)
}

pub fn wsl_target(distro: &str) -> String {
    format!("wsl:{distro}")
}
