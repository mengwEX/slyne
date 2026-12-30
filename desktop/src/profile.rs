use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub const STABLE: bool = cfg!(feature = "stable");
pub const CHANNEL: &str = if STABLE { "Slyne" } else { "Slyne.Dev" };

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppRule {
    pub path: String,
    pub provider: String,
    pub node: Option<String>,
    pub rule_set: Option<String>,
    pub enabled: bool,
    pub include_children: bool,
}

impl Default for AppRule {
    fn default() -> Self {
        Self {
            path: String::new(),
            provider: String::new(),
            node: None,
            rule_set: None,
            enabled: true,
            include_children: true,
        }
    }
}

impl AppRule {
    pub fn label(&self) -> &str {
        Path::new(&self.path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&self.path)
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleSet {
    pub name: String,
    pub proxy: Vec<String>,
    pub direct: Vec<String>,
    pub fallback: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Provider {
    pub name: String,
    pub source: String,
    pub host: String,
    pub upstream: u16,
    pub catalog: Option<String>,
    pub labels: Vec<String>,
    pub default: Option<String>,
    pub file_name: String,
    pub secret: String,
}

impl Default for Provider {
    fn default() -> Self {
        Self {
            name: String::new(),
            source: "url".into(),
            host: "127.0.0.1".into(),
            upstream: 1080,
            catalog: None,
            labels: vec![],
            default: None,
            file_name: String::new(),
            secret: String::new(),
        }
    }
}

impl Provider {
    pub fn config(&self, slot: usize) -> Value {
        let select = self
            .default
            .as_ref()
            .and_then(|name| self.labels.iter().position(|label| label == name))
            .map(|i| i + 1)
            .unwrap_or(1);
        let manual = if self.source == "socks" {
            json!([{ "type": "socks5", "server": self.host, "port": self.upstream, "udp": true }])
        } else {
            json!([])
        };
        json!({
            "name": self.name, "catalog": self.catalog, "select_node": select,
            "subscription_file": (self.catalog.is_none() && self.source == "file").then_some(&self.file_name),
            "subscription_env": (self.catalog.is_none() && self.source == "url").then(|| format!("SLYNE_SUBSCRIPTION_{slot}")),
            "manual": manual,
        })
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Profile {
    pub apps: Vec<AppRule>,
    pub sets: Vec<RuleSet>,
    pub providers: Vec<Provider>,
    pub core: PathBuf,
    pub filter: PathBuf,
    pub local: bool,
    pub port: u16,
}

impl Default for Profile {
    fn default() -> Self {
        let bin = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_owned))
            .unwrap_or_default();
        Self {
            apps: vec![],
            sets: vec![],
            providers: vec![],
            core: bin.join("engines").join("mihomo.exe"),
            filter: bin.join("engines").join("ProxiFyre").join("ProxiFyre.exe"),
            local: false,
            port: if STABLE { 17891 } else { 18891 },
        }
    }
}

impl Profile {
    pub fn root() -> Result<PathBuf> {
        Ok(PathBuf::from(
            std::env::var_os("LOCALAPPDATA").context("无法找到 Windows 用户配置目录")?,
        )
        .join(CHANNEL))
    }

    pub fn load(root: &Path) -> Result<Self> {
        match fs::read_to_string(root.join("profile.json")) {
            Ok(text) => serde_json::from_str(text.trim_start_matches('\u{feff}'))
                .context("配置无法读取。原文件已保留。"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        fs::create_dir_all(root)?;
        let mut out = tempfile::NamedTempFile::new_in(root)?;
        serde_json::to_writer(out.as_file_mut(), self)?;
        out.as_file_mut().flush()?;
        out.persist(root.join("profile.json"))?;
        Ok(())
    }

    pub fn engine_json(&self) -> Value {
        json!({
            "core": self.core, "proxifyre": self.filter, "port": self.port, "apps": self.apps,
            "rule_sets": self.sets,
            "providers": self.providers.iter().enumerate().map(|(i, p)| p.config(i)).collect::<Vec<_>>(),
        })
    }
}

pub fn domains(text: &str) -> Result<Vec<String>> {
    let mut result = std::collections::BTreeSet::new();
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let domain = line.to_ascii_lowercase();
        ensure!(
            domain.len() <= 253
                && domain.parse::<std::net::IpAddr>().is_err()
                && domain.split('.').all(|s| !s.is_empty()
                    && s.len() <= 63
                    && !s.starts_with('-')
                    && !s.ends_with('-')
                    && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')),
            "请输入域名后缀，每行一个。"
        );
        result.insert(domain);
    }
    Ok(result.into_iter().collect())
}
