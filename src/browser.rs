//! Explicit opt-in browser profiles, not OS process identification.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    #[serde(default)]
    pub rules: Vec<Rule>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    kind: Kind,
    domain: String,
    route: Route,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
enum Kind { Exact, Suffix }
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Route { Direct, Proxy }

impl Profile {
    fn ordered(&self) -> Result<Vec<(&Rule, String)>> {
        ensure!(self.rules.len() <= 512, "too many browser rules");
        let mut out = Vec::with_capacity(self.rules.len());
        let mut seen = std::collections::HashSet::with_capacity(self.rules.len());
        for rule in &self.rules {
            let domain = rule.domain.to_ascii_lowercase();
            ensure!(super::config::valid_domain(&domain) && domain.contains('.')
                && !domain.ends_with(".localhost") && domain.parse::<std::net::IpAddr>().is_err()
                && domain.rsplit('.').next().is_some_and(|label| label.bytes().any(|b| b.is_ascii_alphabetic())),
                "invalid browser rule domain; use ASCII DNS labels without a wildcard");
            ensure!(seen.insert((rule.kind, domain.clone())),
                "duplicate browser rule match");
            out.push((rule,domain));
        }
        out.sort_by_key(|(rule, domain)| (rule.kind != Kind::Exact, std::cmp::Reverse(domain.len())));
        Ok(out)
    }

    /// Validate with exactly the same rules used by PAC and the engine.
    pub fn normalized(mut self) -> Result<Self> {
        self.ordered()?;
        for rule in &mut self.rules {
            rule.domain.make_ascii_lowercase();
        }
        Ok(self)
    }

    pub fn trace_configured(&self, profile: &str, hostname: &str, selected: usize, path: &std::path::Path) -> Result<Value> {
        let mut trace = self.trace(profile, hostname, selected)?;
        if trace["exit"] == "selected_node" && let Some(preference) = crate::sources::preference(path)? {
            let fields = trace.as_object_mut().expect("browser trace is an object");
            fields.remove("node_ordinal");
            fields.insert("source_preference".into(), preference);
        }
        Ok(trace)
    }

    pub fn engine_rules(&self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for (r, d) in self.ordered()? {
            let kind = if r.kind == Kind::Exact { "DOMAIN" } else { "DOMAIN-SUFFIX" };
            let target = if r.route == Route::Proxy { "DEV" } else { "DIRECT" };
            out.push(format!("{kind},{d},{target}"));
        }
        out.push("MATCH,DIRECT".into());
        Ok(out)
    }

    pub fn pac(&self, port: u16) -> Result<String> {
        ensure!(port >= 1024, "invalid browser loopback port");
        let mut out = String::from("function FindProxyForURL(url, host) {\n  host = host.toLowerCase().replace(/\\.$/, '');\n");
        for (rule, name) in self.ordered()? {
            let quoted = serde_json::to_string(&name)?;
            let mut then = format!("host === {quoted}");
            if rule.kind == Kind::Suffix {
                then.push_str(&format!(" || dnsDomainIs(host, {suffix})", suffix=serde_json::to_string(&format!(".{name}"))?));
            }
            let action = if rule.route == Route::Proxy { format!("PROXY 127.0.0.1:{port}") } else { "DIRECT".into() };
            out.push_str(&format!("  if ({then}) return '{action}';\n"));
        }
        out.push_str("  return 'DIRECT';\n}\n");
        Ok(out)
    }

    pub fn trace(&self, profile: &str, hostname: &str, selected: usize) -> Result<Value> {
        let host = hostname.trim_end_matches('.').to_ascii_lowercase();
        ensure!(super::config::valid_domain(&host), "pass a hostname, not a URL");
        let ordered = self.ordered()?;
        let hit = ordered.iter().find(|(r,d)| host == d.as_str()
            || (r.kind == Kind::Suffix && host.strip_suffix(d.as_str()).is_some_and(|pre| pre.ends_with('.'))));
        Ok(match hit {
            Some((r, domain)) => {
                let rule = if r.kind == Kind::Exact { "exact" } else { "suffix" };
                if r.route == Route::Proxy {
                    json!({"schema":1,"live":false,"profile":profile,"hostname":host,"rule":rule,
                        "matched_domain":domain,"exit":"selected_node","node_ordinal":selected,"fallback":null})
                } else {
                    json!({"schema":1,"live":false,"profile":profile,"hostname":host,"rule":rule,
                        "matched_domain":domain,"exit":"direct","fallback":null})
                }
            }
            None => json!({"schema":1,"live":false,"profile":profile,"hostname":host,"rule":"default","exit":"direct","fallback":null}),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn precedence_dot_boundary_and_proxy_has_no_fallback() {
        let p: Profile = toml::from_str(r#"
            rules = [
              { kind = "suffix", domain = "EXAMPLE.test", route = "proxy" },
              { kind = "exact", domain = "direct.example.test", route = "direct" },
              { kind = "suffix", domain = "closed.example.test", route = "direct" },
            ]
        "#).unwrap();
        assert_eq!(p.trace("test","direct.example.test",1).unwrap()["exit"],"direct");
        assert_eq!(p.trace("test","DIRECT.EXAMPLE.TEST.",1).unwrap()["rule"],"exact");
        assert_eq!(p.trace("test","x.closed.example.test",1).unwrap()["exit"],"direct");
        assert_eq!(p.trace("test","x.example.test",1).unwrap()["exit"],"selected_node");
        assert_eq!(p.trace("test","notexample.test",1).unwrap()["rule"],"default");
        assert!(p.trace("test","example.test",1).unwrap()["fallback"].is_null());
        assert!(!p.pac(17891).unwrap().contains("; DIRECT"));
        assert_eq!(p.engine_rules().unwrap(), ["DOMAIN,direct.example.test,DIRECT",
            "DOMAIN-SUFFIX,closed.example.test,DIRECT", "DOMAIN-SUFFIX,example.test,DEV","MATCH,DIRECT"]);
    }
}
