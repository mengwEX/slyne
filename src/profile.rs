use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppRule {
    pub name: String,
    pub path: String,
    pub members: Vec<String>,
    pub wsl_distribution: Option<String>,
    pub provider: String,
    pub node: Option<String>,
    pub selector: Option<String>,
    pub rule_set: Option<String>,
    pub enabled: bool,
    pub include_children: bool,
}

impl Default for AppRule {
    fn default() -> Self {
        Self {
            name: String::new(),
            path: String::new(),
            members: vec![],
            wsl_distribution: None,
            provider: String::new(),
            node: None,
            selector: None,
            rule_set: None,
            enabled: true,
            include_children: true,
        }
    }
}

impl AppRule {
    pub fn label(&self) -> &str {
        if let Some(distro) = self.wsl_distribution.as_deref()
            && (self.name.is_empty() || self.name.strip_prefix("WSL · ") == Some(distro))
        {
            return "WSL";
        }
        if !self.name.is_empty() {
            return &self.name;
        }
        Path::new(&self.path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&self.path)
    }

    pub fn target(&self) -> String {
        self.wsl_distribution
            .as_ref()
            .map_or_else(|| self.path.clone(), |name| format!("wsl:{name}"))
    }

    pub fn engine_entry(&self, providers: &[Provider]) -> Value {
        let node = match &self.selector {
            Some(selector) => Some(
                providers
                    .iter()
                    .find(|p| p.name == self.provider)
                    .and_then(|p| p.selectors.get(selector))
                    .map(String::as_str)
                    .unwrap_or(""),
            ),
            None => self.node.as_deref(),
        };
        json!({
            "path": self.path, "members": self.members, "wsl_distribution": self.wsl_distribution,
            "provider": self.provider, "node": node, "rule_set": self.rule_set,
            "enabled": self.enabled, "include_children": self.include_children,
        })
    }

    pub fn contains(&self, path: &str) -> bool {
        let key = crate::targets::identity(path);
        self.paths().any(|p| crate::targets::identity(p) == key)
    }

    pub fn paths(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.path)
            .chain(&self.members)
            .filter(|p| !p.is_empty())
    }

    fn keys(&self) -> impl Iterator<Item = String> + '_ {
        self.paths()
            .map(|path| crate::targets::identity(path))
            .chain(self.wsl_distribution.iter().map(|_| "wsl:vm".to_owned()))
    }
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleSet {
    pub name: String,
    pub proxy: Vec<String>,
    pub direct: Vec<String>,
    pub fallback: String,
    pub imported: Option<crate::subscription::ClashRules>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    pub selectors: std::collections::BTreeMap<String, String>,
    pub quota: Option<crate::subscription::Quota>,
    pub refreshed: u64,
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
            selectors: Default::default(),
            quota: None,
            refreshed: 0,
        }
    }
}

impl Provider {
    pub fn set_selector(&mut self, name: &str, node: &str) -> Result<()> {
        ensure!(
            !name.is_empty()
                && name.chars().count() <= 32
                && !name.chars().any(char::is_control)
                && name != "默认节点",
            "选择器名称须为 1 到 32 个有效字符，不能使用“默认节点”。"
        );
        ensure!(
            self.labels.iter().any(|n| n == node),
            "节点已失效，请重新选择。"
        );
        self.selectors.insert(name.into(), node.into());
        Ok(())
    }
    pub fn validate_selectors(&self) -> Result<()> {
        for (name, node) in &self.selectors {
            ensure!(
                self.labels.contains(node),
                "选择器「{name}」的节点已失效，请先更换节点。"
            );
        }
        Ok(())
    }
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

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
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
            port: 17891,
        }
    }
}

impl Profile {
    pub fn root(channel: &str) -> Result<PathBuf> {
        Ok(PathBuf::from(
            std::env::var_os("LOCALAPPDATA").context("无法找到 Windows 用户配置目录")?,
        )
        .join(channel))
    }

    fn stored(root: &Path) -> Result<Self> {
        match fs::read_to_string(root.join("profile.json")) {
            Ok(text) => serde_json::from_str(text.trim_start_matches('\u{feff}'))
                .context("配置无法读取。原文件已保留。"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self {
                port: if root.ends_with("Slyne.Dev") {
                    18891
                } else {
                    17891
                },
                ..Self::default()
            }),
            Err(e) => Err(e.into()),
        }
    }

    // A previous desktop could save multiple versions of a Store app using
    // different nodes. Prefer enabled entries, then the last added one.
    // Only remove the conflicting executable from a multi-entry rule.
    pub fn load_with_changes(root: &Path) -> Result<(Self, Vec<String>)> {
        let mut profile = Self::stored(root)?;
        let mut changes = Vec::new();
        for app in &mut profile.apps {
            if app.wsl_distribution.is_none()
                && app.members.is_empty()
                && crate::wsl::launcher(&app.path)
                && let Some(distro) = crate::wsl::registered().into_iter().next()
            {
                if app.name.is_empty() || app.name.eq_ignore_ascii_case("wsl") {
                    app.name = format!("WSL · {distro}");
                }
                app.path.clear();
                app.include_children = false;
                app.wsl_distribution = Some(distro);
                changes.push("WSL".into());
            }
        }
        let mut seen = HashSet::new();
        let mut remove = HashSet::new();
        for enabled in [true, false] {
            for (i, app) in profile.apps.iter_mut().enumerate().rev() {
                if app.enabled != enabled {
                    continue;
                }
                let label = app.label().to_owned();
                if let Some(distro) = &app.wsl_distribution {
                    if !seen.insert(format!("wsl:{}", distro.to_lowercase())) {
                        remove.insert(i);
                        changes.push(label);
                    }
                    continue;
                }
                let before = app.paths().count();
                let mut paths = app
                    .paths()
                    .filter(|p| seen.insert(crate::targets::identity(p)))
                    .cloned()
                    .collect::<Vec<_>>();
                if paths.len() < before {
                    changes.push(label);
                    if paths.is_empty() {
                        remove.insert(i);
                    } else {
                        app.path = paths.remove(0);
                        app.members = paths;
                    }
                }
            }
        }
        for i in (0..profile.apps.len()).rev().filter(|i| remove.contains(i)) {
            profile.apps.remove(i);
        }
        Ok((profile, changes))
    }

    pub fn validate_app(&self, app: &AppRule, original: Option<usize>) -> Result<()> {
        let mut keys = HashSet::new();
        ensure!(
            app.keys().all(|key| keys.insert(key)),
            "应用内有重复的入口。"
        );
        ensure!(!keys.is_empty(), "请先选择应用。");
        for (i, existing) in self.apps.iter().enumerate() {
            if Some(i) == original {
                continue;
            }
            ensure!(
                !existing.keys().any(|k| keys.contains(&k)),
                "已在「{}」中配置，请编辑已有应用。",
                existing.label()
            );
            ensure!(
                !existing.label().eq_ignore_ascii_case(app.label()),
                "已有同名应用，请修改名称。"
            );
        }
        Ok(())
    }

    pub fn save_checked(&self, root: &Path, before: &Self) -> Result<()> {
        fs::create_dir_all(root)?;
        let _lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(root.join(".profile.lock"))
            .context("配置正在写入，请稍后重试")?;
        let (current, changes) = Self::load_with_changes(root)?;
        ensure!(
            &current == before,
            "配置已在其他窗口或命令行更改。请返回列表查看最新内容，再继续编辑。"
        );
        if !changes.is_empty() {
            let mut backup = tempfile::Builder::new()
                .prefix("profile-before-merge-")
                .suffix(".json")
                .tempfile_in(root)?;
            std::io::copy(
                &mut fs::File::open(root.join("profile.json"))?,
                backup.as_file_mut(),
            )?;
            backup.as_file().sync_all()?;
            backup.keep()?;
        }
        let mut out = tempfile::NamedTempFile::new_in(root)?;
        serde_json::to_writer(out.as_file_mut(), self)?;
        out.as_file_mut().flush()?;
        out.persist(root.join("profile.json"))?;
        Ok(())
    }

    #[allow(dead_code)] // Used by the desktop source editor.
    pub fn detach_rules(&mut self, name: &str) {
        for r in self
            .sets
            .iter_mut()
            .filter_map(|s| s.imported.as_mut())
            .filter(|r| r.source == name)
        {
            r.source.clear();
        }
    }

    // Bind by source independently of the editable display name. Refresh only
    // the imported layer, retaining local overrides and app references.
    pub fn update_rules(
        &mut self,
        old: Option<&str>,
        name: &str,
        data: Option<crate::subscription::ClashRules>,
    ) {
        let existing = self.sets.iter_mut().find(|r| {
            r.imported
                .as_ref()
                .is_some_and(|v| !v.source.is_empty() && Some(v.source.as_str()) == old)
        });
        let Some(mut data) = data.filter(|d| !d.entries.is_empty() || d.skipped == 0) else {
            if let Some(rule) = existing {
                rule.imported.as_mut().unwrap().source = name.into();
            }
            return;
        };
        data.source = name.into();
        if let Some(rule) = existing {
            if rule
                .imported
                .as_ref()
                .is_some_and(|old| old.fallback == rule.fallback)
            {
                rule.fallback = data.fallback.clone();
            }
            rule.imported = Some(data);
            return;
        }
        let base: String = name.chars().take(32).collect();
        let mut title = format!("{base} · Clash");
        for n in 2.. {
            if !self
                .sets
                .iter()
                .any(|r| r.name.eq_ignore_ascii_case(&title))
            {
                break;
            }
            title = format!("{base} · Clash {n}");
        }
        self.sets.push(RuleSet {
            name: title,
            fallback: data.fallback.clone(),
            imported: Some(data),
            ..Default::default()
        });
    }

    pub fn engine_json(&self) -> Value {
        json!({
            "independent": true,"core": self.core, "proxifyre": self.filter, "port": self.port,
            "apps": self.apps.iter().map(|app|app.engine_entry(&self.providers)).collect::<Vec<_>>(),
            "rule_sets": self.sets,
            "providers": self.providers.iter().enumerate().map(|(i, p)| p.config(i)).collect::<Vec<_>>(),
        })
    }

    pub fn requires_filter(&self) -> bool {
        !self.local && self.apps.iter().any(|app| app.enabled)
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
