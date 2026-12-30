//! Extract nodes and allowlisted routing data. Never run subscription scripts.
use anyhow::{Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose as b64};
use reqwest::Url;
use serde_json::{Value as Json, json};
use serde_yaml_ng::Value;
use std::collections::BTreeMap;

fn decode(text: &str) -> Option<String> {
    let compact: String = text.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    let content = compact.trim_end_matches('=');
    let bytes = b64::STANDARD_NO_PAD
        .decode(content)
        .or_else(|_| b64::URL_SAFE_NO_PAD.decode(content))
        .ok()?;
    String::from_utf8(bytes).ok()
}

fn unescape(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .into_owned()
}

pub fn parse(input: &[u8], meta: &mut crate::subscription::Subscription) -> Result<Vec<Value>> {
    let raw = std::str::from_utf8(input)
        .map_err(|_| anyhow::anyhow!("订阅需要 UTF-8 文本"))?
        .trim_start_matches('\u{feff}')
        .trim();
    let decoded = decode(raw);
    let raw = decoded.as_deref().unwrap_or(raw).trim();
    if let Ok(root) = serde_yaml_ng::from_str::<Value>(raw) {
        if let Some(list) = root.get("proxies").and_then(Value::as_sequence) {
            ensure!(list.len() <= 512, "订阅节点数量超过 512");
            meta.rules = crate::clash::rules(&root);
            return Ok(list.clone());
        }
    }
    let mut out = vec![];
    let mut in_proxy = false;
    for line in raw.lines().map(str::trim) {
        if line.starts_with('[') {
            in_proxy = line.eq_ignore_ascii_case("[Proxy]");
            continue;
        }
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        let item = if in_proxy {
            ini(line)
        } else if line.contains("://") && !line.contains(" = ") {
            uri(line)
        } else {
            continue;
        };
        // A placeholder preserves the count of unrecognized entries.
        out.push(
            item.and_then(|v| serde_yaml_ng::to_value(v).ok())
                .unwrap_or(Value::Null),
        );
        ensure!(out.len() <= 512, "订阅节点数量超过 512");
    }
    if out.is_empty() {
        bail!("未识别到节点。请使用 Clash 节点配置、分享链接列表或 Base64 订阅")
    }
    Ok(out)
}

fn ini(line: &str) -> Option<Json> {
    let (name, body) = line.split_once('=')?;
    let parts: Vec<_> = body.split(',').map(str::trim).collect();
    let kind = parts.first()?.to_ascii_lowercase();
    let kind = match kind.as_str() {
        "shadowsocks" | "ss" => "ss",
        "socks5" => "socks5",
        "https" | "http" => "http",
        "trojan" => "trojan",
        "vmess" => "vmess",
        "vless" => "vless",
        _ => return None,
    };
    let mut v = json!({"name":name.trim(),"type":kind,"server":parts.get(1)?,"port":parts.get(2)?.parse::<u16>().ok()?,"udp":kind!="http"});
    if parts[0].eq_ignore_ascii_case("https") {
        v["tls"] = json!(true);
    }
    for item in parts.iter().skip(3) {
        let Some((k, p)) = item.split_once('=') else {
            continue;
        };
        let key = match k.trim() {
            "encrypt-method" | "method" | "cipher" => "cipher",
            "username" | "password" | "uuid" if matches!(kind, "vmess" | "vless") => "uuid",
            "password" | "username" | "sni" => k.trim(),
            "udp-relay" | "tls" => {
                v[if k.trim() == "tls" { "tls" } else { "udp" }] = json!(matches!(p, "true" | "1"));
                continue;
            }
            _ => continue,
        };
        v[key] = json!(p.trim().trim_matches('"'));
    }
    if kind == "vmess" && v.get("cipher").is_none() {
        v["cipher"] = json!("auto");
    }
    Some(v)
}

fn transport(v: &mut Json, net: &str, path: &str, host: &str) -> Option<()> {
    match net {
        "" | "tcp" | "none" => {}
        "ws" | "websocket" => {
            v["network"] = json!("ws");
            v["ws-opts"] = json!({"path":if path.is_empty(){"/"}else{path}});
            if !host.is_empty() {
                v["ws-opts"]["headers"] = json!({"Host":host});
            }
        }
        "grpc" => {
            v["network"] = json!("grpc");
            v["grpc-opts"] = json!({"grpc-service-name":path});
        }
        _ => return None,
    }
    Some(())
}

fn uri(line: &str) -> Option<Json> {
    let (scheme, data) = line.split_once("://")?;
    let kind = scheme.to_ascii_lowercase();
    let (body, name) = data.split_once('#').unwrap_or((data, ""));
    let name = unescape(name);
    if kind == "ss" {
        let (main, query) = body.split_once('?').unwrap_or((body, ""));
        let full = if main.contains('@') {
            main.into()
        } else {
            decode(main)?
        };
        let (user, addr) = full.rsplit_once('@')?;
        let auth = unescape(user);
        let plain = decode(&auth).unwrap_or(auth);
        let (cipher, pass) = plain.split_once(':')?;
        let url = Url::parse(&format!("ss://{addr}")).ok()?;
        let mut v = json!({"type":"ss","name":name,"server":url.host_str()?.trim_matches(['[',']']),"port":url.port()?,
            "cipher":cipher,"password":pass,"udp":true});
        for (key, value) in Url::parse(&format!("ss://x?{query}")).ok()?.query_pairs() {
            if key != "plugin" {
                continue;
            }
            let mut parts = value.split(';');
            let plugin = match parts.next()? {
                "simple-obfs" | "obfs-local" => "obfs",
                "v2ray-plugin" => "v2ray-plugin",
                _ => return None,
            };
            v["plugin"] = json!(plugin);
            v["plugin-opts"] = json!({});
            for p in parts {
                let (k, val) = p.split_once('=').unwrap_or((p, ""));
                let k = match k {
                    "obfs" => "mode",
                    "obfs-host" => "host",
                    _ => k,
                };
                if matches!(k, "mode" | "host" | "path" | "tls" | "mux") {
                    v["plugin-opts"][k] = if val.is_empty() {
                        json!(true)
                    } else {
                        json!(val)
                    };
                }
            }
        }
        return Some(v);
    }
    if kind == "ssr" {
        let full = decode(body)?;
        let (main, params) = full.split_once("/?").unwrap_or((&full, ""));
        let mut p = main.rsplitn(6, ':');
        let password = decode(p.next()?)?;
        let cipher_fields: Vec<_> = p.collect();
        if cipher_fields.len() != 5 {
            return None;
        }
        let mut v = json!({"type":"ssr","name":name,"server":cipher_fields[4],"port":cipher_fields[3].parse::<u16>().ok()?,
            "protocol":cipher_fields[2],"cipher":cipher_fields[1],"obfs":cipher_fields[0],"password":password,"udp":true});
        for pair in params.split('&') {
            if let Some((k, text)) = pair.split_once('=') {
                let key = match k {
                    "remarks" => "name",
                    "obfsparam" => "obfs-param",
                    "protoparam" => "protocol-param",
                    _ => continue,
                };
                v[key] = json!(decode(text)?);
            }
        }
        return Some(v);
    }
    if kind == "vmess" {
        let item: Json = serde_json::from_str(&decode(body)?).ok()?;
        let get = |key: &str| item[key].as_str().unwrap_or("");
        let port = item["port"].as_u64().or_else(|| get("port").parse().ok())?;
        let mut v = json!({"type":"vmess","name":get("ps"),"server":get("add"),"port":port,"uuid":get("id"),
           "alterId":item["aid"].as_u64().or_else(||get("aid").parse().ok()).unwrap_or(0),
           "cipher":if get("scy").is_empty(){"auto"}else{get("scy")},"udp":true,"tls":get("tls")=="tls"});
        if !get("sni").is_empty() {
            v["servername"] = json!(get("sni"));
        }
        transport(&mut v, get("net"), get("path"), get("host"))?;
        return Some(v);
    }
    let kind = match kind.as_str() {
        "hy2" => "hysteria2",
        "vless" | "trojan" | "hysteria2" | "tuic" | "socks5" => kind.as_str(),
        _ => return None,
    };
    let url = Url::parse(line).ok()?;
    let opts: BTreeMap<_, _> = url.query_pairs().collect();
    let get = |key: &str| opts.get(key).map(|v| v.as_ref()).unwrap_or("");
    let mut v = json!({"type":kind,"name":if name.is_empty(){get("remarks")}else{&name},
        "server":url.host_str()?.trim_matches(['[',']']),"port":url.port()?,"udp":true});
    let auth = unescape(url.username());
    match kind {
        "tuic" | "socks5" => {
            v[if kind == "tuic" { "uuid" } else { "username" }] = json!(auth);
            if let Some(p) = url.password() {
                v["password"] = json!(unescape(p));
            }
        }
        "vless" => {
            v["uuid"] = json!(auth);
            v["tls"] = json!(matches!(get("security"), "tls" | "reality") || get("tls") == "1");
            if get("security") == "reality" {
                v["reality-opts"] = json!({"public-key":get("pbk"),"short-id":get("sid")});
            }
        }
        _ => v["password"] = json!(auth),
    }
    for (k, key) in [
        ("sni", if kind == "vless" { "servername" } else { "sni" }),
        ("flow", "flow"),
        ("fp", "client-fingerprint"),
        ("obfs", "obfs"),
        ("obfs-password", "obfs-password"),
    ] {
        if !get(k).is_empty() {
            v[key] = json!(get(k));
        }
    }
    if !get("alpn").is_empty() {
        v["alpn"] = json!(get("alpn").split(',').collect::<Vec<_>>());
    }
    if matches!(kind, "vless" | "trojan") {
        transport(
            &mut v,
            get("type"),
            if get("type") == "grpc" {
                get("serviceName")
            } else {
                get("path")
            },
            get("host"),
        )?;
    }
    Some(v)
}
