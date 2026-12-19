//! Exact identities for the opt-in, frozen set of live-switchable nodes.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_NODES: usize = 128;

#[derive(Clone, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub source_id: String,
    pub node_id: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub key: Key,
    pub fingerprint: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Roster {
    pub(crate) initial: String,
    pub(crate) aliases: BTreeMap<String, Member>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Apply {
    pub if_session: String,
    pub if_current: Key,
    pub target: Key,
}

#[derive(Deserialize)]
pub struct Group {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "emptyFallback")]
    empty_fallback: String,
    now: String,
    all: Vec<String>,
}

impl Group {
    pub(crate) fn is_proxy_ingress_selector(&self) -> bool {
        self.name == "DEV" && self.kind == "Selector" && self.empty_fallback == "REJECT"
            && self.now == "Node-001" && self.all == ["Node-001"]
    }
}

impl Roster {
    pub fn new() -> Self {
        Self {
            initial: String::new(),
            aliases: BTreeMap::new(),
        }
    }

    pub fn add(&mut self, member: Member, selected: bool) -> Result<String> {
        ensure!(
            self.aliases.len() < MAX_NODES,
            "too_many_nodes_for_live_switch"
        );
        ensure!(
            self.aliases.values().all(|n| n.key != member.key),
            "duplicate_node_identity"
        );
        let alias = format!("Node-{:03}", self.aliases.len() + 1);
        if selected {
            self.initial.clone_from(&alias);
        }
        self.aliases.insert(alias.clone(), member);
        Ok(alias)
    }

    pub fn find(&self, key: &Key) -> Result<(&str, &Member)> {
        self.aliases
            .iter()
            .find(|(_, member)| member.key == *key)
            .map(|(alias, member)| (alias.as_str(), member))
            .context("node_not_loaded_in_running_session")
    }

    pub fn verify(&self, group: &Group) -> Result<&Member> {
        ensure!(
            !self.aliases.is_empty() && self.aliases.len() <= MAX_NODES,
            "bad_live_node_roster"
        );
        ensure!(
            self.aliases
                .keys()
                .enumerate()
                .all(|(i, alias)| *alias == format!("Node-{:03}", i + 1)),
            "bad_live_node_roster"
        );
        ensure!(
            group.name == "DEV" && group.kind == "Selector" && group.empty_fallback == "REJECT",
            "live_node_group_unverified"
        );
        let observed: BTreeSet<_> = group.all.iter().collect();
        ensure!(
            observed.len() == group.all.len()
                && observed.len() == self.aliases.len()
                && self.aliases.keys().all(|alias| observed.contains(alias)),
            "live_node_group_unverified"
        );
        self.aliases
            .get(&group.now)
            .context("live_node_group_unverified")
    }
}

pub fn config(yaml: String) -> Result<String> {
    // The live feature only changes the DEV selector, not network routing rules.
    let mut cfg: serde_yaml_ng::Value = serde_yaml_ng::from_str(&yaml)?;
    cfg["proxy-groups"][0]["empty-fallback"] = "REJECT".into();
    cfg["profile"] = serde_yaml_ng::to_value(json!({"store-selected":false}))?;
    Ok(serde_yaml_ng::to_string(&cfg)?)
}

pub fn view(
    state: &str,
    session: Option<&str>,
    current: Option<&Member>,
    changed: bool,
    applied: bool,
) -> Value {
    json!({"schema":1,"ok":true,"state":state,"scope":"relay_loopback",
        "session_id":session,"current":current.map(|m| &m.key),
        "changed":changed,"applied_live":applied,"persisted":false})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(source: &str) -> Member {
        Member {
            key: Key {
                source_id: source.into(),
                node_id: "same".into(),
            },
            fingerprint: "known".into(),
        }
    }

    #[test]
    fn group_identity_rejects_added_direct_duplicate_and_non_selector() {
        let mut r = Roster::new();
        let a = r.add(member("a"), true).unwrap();
        let b = r.add(member("b"), false).unwrap();
        let mut g = Group {
            name: "DEV".into(),
            kind: "Selector".into(),
            empty_fallback: "REJECT".into(),
            now: b.clone(),
            all: vec![a.clone(), b.clone()],
        };
        assert_eq!(r.verify(&g).unwrap().key.source_id, "b");
        g.all.push("DIRECT".into());
        assert!(r.verify(&g).is_err());
        g.all = vec![a.clone(), b.clone(), b.clone()];
        assert!(r.verify(&g).is_err());
        g.all = vec![a, b];
        g.empty_fallback = "DIRECT".into();
        assert!(r.verify(&g).is_err());
    }
}
