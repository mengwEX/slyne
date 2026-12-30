use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Quota {
    pub upload: Option<u64>,
    pub download: Option<u64>,
    pub total: Option<u64>,
    pub expire: Option<u64>,
}

impl Quota {
    pub fn used(&self) -> Option<u64> {
        Some(self.upload?.saturating_add(self.download?))
    }
    pub fn remaining(&self) -> Option<u64> {
        Some(self.total?.saturating_sub(self.used()?))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuleFeed {
    pub behavior: String,
    pub format: String,
    pub sealed_url: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ClashRules {
    pub source: String,
    pub entries: Vec<String>,
    pub fallback: String,
    pub skipped: usize,
    pub skipped_types: Vec<String>,
    pub feeds: Vec<RuleFeed>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Subscription {
    pub quota: Option<Quota>,
    pub rules: Option<ClashRules>,
    pub refreshed: u64,
}
