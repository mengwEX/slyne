//! Convert only declarative match conditions. Listener, resolver, script,
//! filesystem, credential and controller settings never come from the feed.
use crate::subscription::{ClashRules, Quota, RuleFeed};
use serde_yaml_ng::Value;
use std::collections::HashMap;

pub fn quota(value: &str) -> Option<Quota> {
    let mut q = Quota::default();
    for pair in value.split(';') {
        let Some((key, raw)) = pair.split_once('=') else {
            continue;
        };
        let Ok(n) = raw.trim().parse::<u64>() else {
            continue;
        };
        match key.trim().to_ascii_lowercase().as_str() {
            "upload" => q.upload = Some(n),
            "download" => q.download = Some(n),
            "total" if n > 0 => q.total = Some(n),
            "expire" if n > 0 && n < 253402300800 => q.expire = Some(n),
            _ => {}
        }
    }
    (q != Quota::default()).then_some(q)
}

fn action(name: &str) -> Option<&'static str> {
    match name.to_ascii_uppercase().as_str() {
        "" | "PASS" | "COMPATIBLE" => None,
        "DIRECT" => "DIRECT".into(),
        "REJECT" | "REJECT-DROP" => "REJECT".into(),
        _ => Some("SLYNE"),
    }
}

fn valid(kind: &str, value: &str) -> bool {
    if value.is_empty()
        || value.len() > 253
        || value.contains([',', '\n', '\r'])
        || value.chars().any(char::is_control)
    {
        return false;
    }
    match kind {
        "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" => value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c)),
        "IP-CIDR" | "IP-CIDR6" => value.split_once('/').is_some_and(|(addr, mask)| {
            let Ok(bits) = mask.parse::<u8>() else {
                return false;
            };
            if kind == "IP-CIDR6" {
                bits <= 128 && addr.parse::<std::net::Ipv6Addr>().is_ok()
            } else {
                bits <= 32 && addr.parse::<std::net::Ipv4Addr>().is_ok()
            }
        }),
        "DST-PORT" => value.parse::<u16>().is_ok_and(|p| p > 0),
        "NETWORK" => matches!(value.to_ascii_lowercase().as_str(), "tcp" | "udp"),
        "RULE-SET" => value.parse::<usize>().is_ok(),
        _ => false,
    }
}

// Revalidate saved data before translating the internal feed indices to
// per-route identifiers. Reject malformed entries rather than executing YAML.
pub fn checked(line: &str, count: usize) -> Option<(&str, &str, &str, bool)> {
    let mut parts = line.split(',');
    let (kind, value, policy) = (parts.next()?, parts.next()?, parts.next()?);
    let flag = parts.next();
    if !valid(kind, value)
        || !matches!(policy, "SLYNE" | "DIRECT" | "REJECT")
        || parts.next().is_some()
        || flag.is_some_and(|f| {
            f != "no-resolve" || !matches!(kind, "IP-CIDR" | "IP-CIDR6" | "RULE-SET")
        })
        || (kind == "RULE-SET" && value.parse::<usize>().ok()? >= count)
    {
        return None;
    }
    Some((kind, value, policy, flag.is_some()))
}

pub fn feed_url(link: &str) -> Option<reqwest::Url> {
    let url = reqwest::Url::parse(link).ok()?;
    let host = url.domain()?;
    (url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && host.contains('.')
        && !host.ends_with(".local")
        && !host.ends_with(".localhost"))
    .then_some(url)
}
fn feed(spec: &Value) -> Option<RuleFeed> {
    if spec.get("type")?.as_str()? != "http" {
        return None;
    }
    let behavior = spec.get("behavior")?.as_str()?;
    let format = spec.get("format").and_then(Value::as_str).unwrap_or("yaml");
    if !matches!(behavior, "classical" | "ipcidr" | "domain")
        || !matches!(format, "text" | "yaml" | "mrs")
        || (format == "mrs" && behavior == "classical")
    {
        return None;
    }
    let url = feed_url(spec.get("url")?.as_str()?)?;
    Some(RuleFeed {
        behavior: behavior.into(),
        format: format.into(),
        sealed_url: crate::vault::seal_text(url.as_str()).ok()?,
    })
}

pub fn rules(root: &Value) -> Option<ClashRules> {
    let lines = root.get("rules")?.as_sequence()?;
    if lines.is_empty() {
        return None;
    }
    let mut out = ClashRules {
        fallback: "proxy".into(),
        ..Default::default()
    };
    let mut feeds = HashMap::new();
    for (index, row) in lines.iter().enumerate() {
        if out.entries.len() >= 32000 {
            out.skipped += lines.len() - index;
            break;
        }
        let Some(line) = row.as_str() else {
            out.skipped += 1;
            continue;
        };
        let fields: Vec<_> = line.split(',').map(str::trim).collect();
        let mut kind = fields[0].to_ascii_uppercase();
        let china = kind == "GEOIP" && fields.get(1).is_some_and(|s| s.eq_ignore_ascii_case("CN"));
        if china {
            kind = "RULE-SET".into();
        }
        if !matches!(
            kind.as_str(),
            "DOMAIN"
                | "DOMAIN-SUFFIX"
                | "DOMAIN-KEYWORD"
                | "IP-CIDR"
                | "IP-CIDR6"
                | "RULE-SET"
                | "NETWORK"
                | "DST-PORT"
                | "MATCH"
                | "FINAL"
        ) {
            let category = match kind.as_str() {
                "GEOIP" | "GEOSITE" | "PROCESS-NAME" | "PROCESS-PATH" | "AND" | "OR" | "NOT"
                | "SCRIPT" | "DOMAIN-REGEX" | "IP-ASN" => kind.as_str(),
                _ => "OTHER",
            };
            if !out.skipped_types.iter().any(|s| s == category) {
                out.skipped_types.push(category.into());
            }
            out.skipped += 1;
            continue;
        }
        if matches!(kind.as_str(), "MATCH" | "FINAL") && fields.len() == 2 {
            out.fallback = match action(fields[1]) {
                Some("DIRECT") => "direct",
                Some("REJECT") => "reject",
                Some("SLYNE") => "proxy",
                _ => {
                    out.skipped += 1;
                    continue;
                }
            }
            .into();
            break;
        }
        if !(3..=4).contains(&fields.len()) {
            out.skipped += 1;
            continue;
        }
        let Some(target) = action(fields[2]) else {
            out.skipped += 1;
            continue;
        };
        let mut value = fields[1].to_string();
        if kind == "RULE-SET" {
            let slot = feeds.entry((china,value.clone())).or_insert_with(|| {
                if out.feeds.len() >= 64 {
                    return None;
                }
                let data=if china {
                    RuleFeed{behavior:"ipcidr".into(),format:"mrs".into(),
                        sealed_url:crate::vault::seal_text("https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/geoip/cn.mrs").ok()?}
                }else{
                    let spec = root.get("rule-providers")?.get(value.as_str())?;
                    feed(spec)?
                };
                out.feeds.push(data);
                Some(out.feeds.len() - 1)
            });
            let Some(i) = slot else {
                out.skipped += 1;
                continue;
            };
            value = i.to_string();
        }
        let mut entry = format!("{kind},{value},{target}");
        if let Some(flag) = fields.get(3) {
            entry.push(',');
            entry.push_str(flag);
        }
        if checked(&entry, out.feeds.len()).is_none() {
            out.skipped += 1;
            continue;
        }
        out.entries.push(entry);
    }
    Some(out)
}
