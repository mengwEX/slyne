#![windows_subsystem = "windows"]

mod download;
mod engine;
#[path = "../../src/inventory.rs"]
mod inventory;
#[path = "../../src/profile.rs"]
mod profile;
mod selectors;
#[path = "../../src/session.rs"]
#[allow(dead_code)]
mod session;
mod stories;
#[path = "../../src/subscription.rs"]
mod subscription;
#[path = "../../src/targets.rs"]
mod targets;
mod ui;
#[path = "../../src/vault.rs"]
#[allow(dead_code)]
mod vault;
mod windows;
#[path = "../../src/wsl.rs"]
mod wsl;
#[path = "../../src/wsl_owner.rs"]
mod wsl_owner;

use anyhow::{Context, Result, ensure};
use engine::Event;
use profile::{AppRule, Profile, Provider, RuleSet};
const STABLE: bool = cfg!(feature = "stable");
const CHANNEL: &str = if STABLE { "Slyne" } else { "Slyne.Dev" };
use rune::{
    App, AppHandle, AppSpec, CloseResponse, FileDialogOptions, SecretInput, TextEdit, Tray,
    TrayEvent, TrayIcon, TrayItem, TraySpec, Tx,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Apps,
    Nodes,
    Sources,
    Rules,
    Setup,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Editing {
    None,
    App,
    Rule,
    Source,
    PickApp,
}
#[derive(Clone, Copy)]
enum FileFor {
    App,
    Source,
    Core,
    Filter,
}

struct State {
    root: PathBuf,
    profile: Profile,
    message: String,
    page: Page,
    editing: Editing,
    original: Option<usize>,
    draft_app: AppRule,
    draft_source: Provider,
    label: TextEdit,
    proxy_domains: TextEdit,
    direct_domains: TextEdit,
    host: TextEdit,
    upstream: TextEdit,
    url: SecretInput,
    fallback_direct: bool,
    fallback_reject: bool,
    elevate_on_open: bool,
    traffic: Option<engine::Traffic>,
    search: TextEdit,
    inventory: Vec<inventory::Application>,
    nodes_search: TextEdit,
    expanded: bool,
    confirm_delete: bool,
    base_port: TextEdit,
    missing: Vec<&'static str>,
    busy: bool,
    tray: bool,
    ready: bool,
    stopping: bool,
    pending: bool,
    resume: bool,
    stop: Option<mpsc::Sender<engine::Changes>>,
    nodes: selectors::Panel,
    sync_waiting: bool,
    retry_update: bool,
    ports: HashMap<String, u16>,
    icons: HashMap<String, Option<rune::Pixels>>,
    app: Option<AppHandle<Self>>,
    checking_update: bool,
    update: Option<download::Update>,
    downloaded: Option<PathBuf>,
    install_after_stop: Option<download::VerifiedUpdate>,
    update_text: String,
    driver_restart: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            root: PathBuf::new(),
            profile: Profile::default(),
            message: String::new(),
            page: Page::Apps,
            editing: Editing::None,
            original: None,
            draft_app: AppRule::default(),
            draft_source: Provider::default(),
            label: TextEdit::new(""),
            proxy_domains: TextEdit::new(""),
            direct_domains: TextEdit::new(""),
            host: TextEdit::new("127.0.0.1"),
            upstream: TextEdit::new("1080"),
            url: SecretInput::new(""),
            fallback_direct: false,
            fallback_reject: false,
            elevate_on_open: false,
            traffic: None,
            search: TextEdit::new(""),
            inventory: vec![],
            nodes_search: TextEdit::new(""),
            expanded: false,
            confirm_delete: false,
            base_port: TextEdit::new(""),
            missing: vec![],
            busy: false,
            tray: false,
            ready: false,
            stopping: false,
            pending: false,
            resume: false,
            stop: None,
            nodes: Default::default(),
            sync_waiting: false,
            retry_update: false,
            ports: HashMap::new(),
            icons: HashMap::new(),
            app: None,
            checking_update: false,
            update: None,
            downloaded: None,
            install_after_stop: None,
            update_text: String::new(),
            driver_restart: false,
        }
    }
}

impl State {
    fn note(&mut self, message: impl Into<String>) {
        self.message = message.into();
    }

    fn page(&mut self, page: Page) {
        self.nodes.cancel();
        self.nodes_search = TextEdit::new("");
        self.page = page;
        self.original = None;
        self.confirm_delete = false;
        self.expanded = false;
        self.editing = Editing::None;
        self.url = SecretInput::new("");
        self.message.clear();
        self.flush_external();
        if page == Page::Setup {
            self.missing = download::missing(&self.profile);
        }
    }

    fn load_icons(&mut self) {
        let Some(handle) = self.app.clone() else {
            return;
        };
        self.icons
            .retain(|p, _| self.profile.apps.iter().any(|a| &a.path == p));
        let paths: Vec<_> = self
            .profile
            .apps
            .iter()
            .map(|a| a.path.clone())
            .filter(|p| !p.is_empty() && !self.icons.contains_key(p))
            .collect();
        if paths.is_empty() {
            return;
        }
        for path in &paths {
            self.icons.insert(path.clone(), None);
        }
        thread::spawn(move || {
            let result: Vec<_> = paths
                .into_iter()
                .map(|p| {
                    let icon = windows::app_icon(&p);
                    (p, icon)
                })
                .collect();
            handle.update(move |s, _| {
                for (path, icon) in result {
                    if let Some(slot) = s.icons.get_mut(&path) {
                        *slot = icon;
                    }
                }
            });
        });
    }

    fn accept_profile(&mut self, next: Profile) {
        if self.stop.is_some() && !self.pending {
            let live = self.ready
                && !self.stopping
                && engine::changes(&self.profile, &next).is_some_and(|changes| {
                    changes.is_empty()
                        || self
                            .stop
                            .as_ref()
                            .is_some_and(|tx| tx.send(changes).is_ok())
                });
            self.pending = !live;
        }
        self.profile = next;
        self.load_icons();
        if self.stop.is_some() && !self.profile.apps.iter().any(|a| a.enabled) {
            self.stop(false);
        }
    }

    fn persist(&mut self, next: Profile) -> Result<()> {
        if next == self.profile {
            return Ok(());
        }
        if let Err(error) = next.save_checked(&self.root, &self.profile) {
            self.sync_waiting = true;
            self.flush_external();
            return Err(error);
        }
        self.accept_profile(next);
        Ok(())
    }

    fn flush_external(&mut self) {
        if !self.sync_waiting || self.busy || self.editing != Editing::None {
            return;
        }
        self.sync_waiting = false;
        if let Err(err) = self.sync_profile() {
            self.note(err.to_string());
        }
    }

    fn sync_profile(&mut self) -> Result<bool> {
        let (saved, _) = Profile::load_with_changes(&self.root)?;
        if saved == self.profile {
            return Ok(false);
        }
        self.nodes.reset();
        self.accept_profile(saved);
        self.base_port = TextEdit::new(&self.profile.port.to_string());
        self.editing = Editing::None;
        self.missing = download::missing(&self.profile);

        Ok(true)
    }

    fn show_result(&mut self, result: Result<()>) {
        match result {
            Ok(()) => self.message.clear(),
            Err(err) => self.note(err.to_string()),
        }
    }

    fn job<T: Send + 'static>(
        &mut self,
        text: &str,
        work: impl FnOnce() -> Result<T> + Send + 'static,
        finish: impl FnOnce(&mut Self, T, &mut Tx) -> Result<()> + Send + 'static,
    ) {
        if self.busy {
            return;
        }
        let Some(handle) = self.app.clone() else {
            return;
        };
        self.busy = true;
        self.note(text);
        thread::spawn(move || {
            let result = work();
            handle.update(move |state, tx| {
                state.busy = false;
                state.message.clear();
                if let Err(err) = result.and_then(|value| finish(state, value, tx)) {
                    state.note(err.to_string());
                }
                state.flush_external();
                if state.page == Page::Setup {
                    state.missing = download::missing(&state.profile);
                }
            });
        });
    }

    fn start(&mut self, _tx: &mut Tx) -> Result<()> {
        if self.root.as_os_str().is_empty() || self.busy || self.stopping || self.stop.is_some() {
            return Ok(());
        }
        self.flush_external();
        ensure!(
            self.profile.apps.iter().any(|a| a.enabled),
            "请先添加并启用一个应用。"
        );
        self.missing = download::missing(&self.profile);
        if !self.missing.is_empty() || (self.profile.requires_filter() && self.driver_restart) {
            self.page(Page::Setup);
            self.note(if self.driver_restart {
                "驱动已安装，重启 Windows 后可启动接管。".to_owned()
            } else {
                format!("启动前请准备 {}。", self.missing.join("、"))
            });
            return Ok(());
        }
        let handle = self.app.clone().context("界面正在初始化")?;
        let profile = self.profile.clone();
        let (control, closed) = mpsc::channel();
        self.stop = Some(control);
        self.message.clear();
        thread::spawn(move || {
            let target = handle.clone();
            match engine::start(&profile, move |event| {
                target.update(move |s, tx| s.engine_event(event, tx));
            }) {
                Ok(mut input) => {
                    use std::io::Write;
                    while let Ok(changes) = closed.recv() {
                        if serde_json::to_writer(&mut input, &changes).is_err()
                            || input.write_all(b"\n").is_err()
                        {
                            break;
                        }
                    }
                }
                Err(error) => {
                    handle.update(move |s, tx| s.engine_event(Event::Ended(Err(error)), tx))
                }
            }
        });
        Ok(())
    }

    fn start_admin(&mut self) {
        if self.stop.is_some() || self.stopping || self.busy {
            return;
        }
        self.job(
            "等待 Windows 授权…",
            || {
                windows::shell(
                    std::env::current_exe()?,
                    &format!("--start-as-admin {}", windows::user_sid()?),
                    true,
                    false,
                )?;
                Ok(())
            },
            |_, _, tx| {
                tx.quit();
                Ok(())
            },
        );
    }

    fn engine_event(&mut self, event: Event, tx: &mut Tx) {
        match event {
            Event::Ready(r) if !self.stopping => {
                self.ready = true;
                if self.retry_update && !self.root.join("manual-updates").exists() {
                    self.check_update();
                }
                self.ports = r
                    .listeners
                    .into_iter()
                    .flat_map(|l| {
                        l.apps
                            .into_iter()
                            .chain(l.saved_targets)
                            .map(move |p| (p, l.port))
                    })
                    .collect();
                self.message.clear();
            }
            Event::Ready(_) => {}
            Event::Switched(ok) => {
                if !ok && !self.stopping {
                    self.pending = true;
                    self.note("节点未能在线切换。原会话仍在运行，请检查节点是否支持 UDP。");
                }
            }
            Event::Traffic(sample) => {
                if self.ready && !self.stopping {
                    self.traffic = sample;
                }
            }
            Event::Ended(result) => {
                self.traffic = None;
                drop(self.stop.take());
                self.ready = false;
                self.pending = false;
                self.ports.clear();
                if self.stopping {
                    self.message.clear();
                } else {
                    self.show_result(result);
                }
                self.stopping = false;
                if let Some(installer) = self.install_after_stop.take() {
                    self.finish_install(installer, tx);
                    return;
                }
                if std::mem::take(&mut self.resume) {
                    if let Err(err) = self.start(tx) {
                        self.note(format!("{err:#}"));
                    }
                }
            }
        }
    }

    fn power(&mut self, tx: &mut Tx) {
        if self.stop.is_some() {
            self.stop(false);
        } else if let Err(err) = self.start(tx) {
            self.note(format!("{err:#}"));
        }
    }

    fn stop(&mut self, resume: bool) {
        if self.stop.is_some() {
            self.resume = resume;
            self.stopping = true;
            drop(self.stop.take());
            self.message.clear();
        }
    }

    fn choose_file(&mut self, tx: &mut Tx, action: FileFor) {
        let title = match action {
            FileFor::App => "选择 Windows 应用",
            FileFor::Source => "选择订阅文件",
            FileFor::Core => "选择 Mihomo 可执行文件",
            FileFor::Filter => "选择 ProxiFyre.exe",
        };
        tx.open_file(
            FileDialogOptions {
                title: title.into(),
                ..Default::default()
            }
            .add_to_recent(false),
            move |s: &mut Self, answer, _| {
                let result = match answer {
                    Ok(Some(path)) => s.accept_file(path, action),
                    Ok(None) => Ok(()),
                    Err(_) => Err(anyhow::anyhow!("无法打开文件选择窗口")),
                };
                s.show_result(result);
            },
        );
    }

    fn choose_members(&mut self, tx: &mut Tx, append: bool) {
        tx.open_files(
            FileDialogOptions {
                title: "选择同一应用组的可执行文件".into(),
                ..Default::default()
            }
            .add_to_recent(false),
            move |s: &mut Self, answer, _| {
                let result = match answer {
                    Ok(Some(files)) if !files.is_empty() => s.accept_members(files, append),
                    Ok(_) => Ok(()),
                    Err(_) => Err(anyhow::anyhow!("无法打开文件选择窗口")),
                };
                s.show_result(result);
            },
        );
    }

    fn executable(path: &Path) -> Result<String> {
        ensure!(
            path.is_absolute() && path.is_file(),
            "请选择本机已有的文件。"
        );
        let full = path.to_str().context("无法读取应用路径")?.to_owned();
        ensure!(!wsl::launcher(&full), "请选择列表里的 WSL 应用。");
        ensure!(
            inventory::selectable(&full) && !full.starts_with(r"\\"),
            "请选择可单独接管的本机 EXE。"
        );
        Ok(full)
    }

    fn accept_members(&mut self, files: Vec<PathBuf>, append: bool) -> Result<()> {
        if !append && files.len() == 1 && wsl::launcher(&files[0].to_string_lossy()) {
            return self.choose_wsl();
        }
        let mut paths = files
            .iter()
            .map(|file| Self::executable(file))
            .collect::<Result<Vec<_>>>()?;
        if !append
            && paths.len() == 1
            && let Some(index) = self
                .profile
                .apps
                .iter()
                .position(|app| app.contains(&paths[0]))
        {
            self.edit_app(index);
            return Ok(());
        }
        for path in &paths {
            ensure!(
                !self
                    .profile
                    .apps
                    .iter()
                    .enumerate()
                    .any(|(i, app)| (Some(i) != self.original || !append) && app.contains(path)),
                "所选 EXE 已在另一个应用组中。"
            );
        }
        if !append {
            let first = paths.remove(0);
            self.accept_file(first.into(), FileFor::App)?;
        }
        for path in paths {
            if !self.draft_app.contains(&path) {
                self.draft_app.members.push(path);
            }
        }
        Ok(())
    }

    fn accept_file(&mut self, path: PathBuf, action: FileFor) -> Result<()> {
        ensure!(
            path.is_absolute() && path.is_file(),
            "请选择本机已有的文件。"
        );
        if matches!(action, FileFor::App | FileFor::Core | FileFor::Filter) {
            ensure!(
                path.extension()
                    .is_some_and(|n| n.eq_ignore_ascii_case("exe")),
                "请选择 EXE 文件。"
            );
        }
        match action {
            FileFor::App => {
                let full = Self::executable(&path)?;
                if let Some(index) = self.profile.apps.iter().position(|a| a.contains(&full)) {
                    self.edit_app(index);
                    return Ok(());
                }
                self.prepare_app_editor();
                let first = self.profile.providers.first().context("请先添加代理商。")?;
                self.draft_app = AppRule {
                    path: full,
                    provider: first.name.clone(),
                    node: None,
                    ..Default::default()
                };
                self.label = TextEdit::new(self.draft_app.label());
                self.editing = Editing::App;
                self.original = None;
            }
            FileFor::Source => {
                self.draft_source.source = "file".into();
                self.draft_source.file_name =
                    path.to_str().context("无法读取订阅文件路径")?.to_owned();
                self.draft_source.catalog = None;
            }
            FileFor::Core | FileFor::Filter => {
                let mut next = self.profile.clone();
                if matches!(action, FileFor::Core) {
                    next.core = path;
                } else {
                    ensure!(
                        download::has_filter(&path),
                        "请选择完整的 ProxiFyre 便携版目录中的 EXE。"
                    );
                    next.filter = path;
                }
                self.persist(next)?;
                self.missing = download::missing(&self.profile);
            }
        }
        Ok(())
    }

    fn prepare_app_editor(&mut self) {
        self.expanded = false;
        self.confirm_delete = false;
        self.nodes_search = TextEdit::new("");
        self.message.clear();
    }

    fn edit_app(&mut self, index: usize) {
        self.prepare_app_editor();
        self.original = Some(index);
        self.draft_app = self.profile.apps[index].clone();
        self.label = TextEdit::new(self.draft_app.label());
        self.editing = Editing::App;
        self.message.clear();
    }

    fn choose_wsl(&mut self) -> Result<()> {
        if let Some(index) = self
            .profile
            .apps
            .iter()
            .position(|a| a.wsl_distribution.is_some())
        {
            self.edit_app(index);
            return Ok(());
        }
        self.prepare_app_editor();
        let first = self.profile.providers.first().context("请先添加代理商。")?;
        self.draft_app = AppRule {
            name: "WSL".into(),
            provider: first.name.clone(),
            wsl_distribution: Some("*".into()),
            include_children: false,
            ..Default::default()
        };
        self.label = TextEdit::new("WSL");
        self.editing = Editing::App;
        self.original = None;
        Ok(())
    }

    fn select_app(&mut self) {
        if self.profile.providers.is_empty() {
            self.page(Page::Sources);
            self.edit_source(None);
            return;
        }
        self.original = None;
        self.inventory.clear();
        self.search = TextEdit::new("");
        self.editing = Editing::PickApp;
        self.job(
            "正在读取运行中的应用…",
            inventory::discover,
            |s, list, _| {
                s.inventory = list;
                Ok(())
            },
        );
    }

    fn save_app(&mut self) {
        let name = self.label.text.trim();
        if name.is_empty() || name.chars().count() > 48 || name.chars().any(char::is_control) {
            self.note("应用名称须为 1 至 48 个有效字符。");
            return;
        }
        self.draft_app.name = name.to_owned();
        if self.draft_app.wsl_distribution.is_some() {
            self.draft_app.wsl_distribution = Some("*".into());
        }
        if let Err(err) = self.profile.validate_app(&self.draft_app, self.original) {
            self.note(err.to_string());
            return;
        }
        let mut next = self.profile.clone();
        if let Some(i) = self.original {
            next.apps[i] = self.draft_app.clone();
        } else {
            next.apps.push(self.draft_app.clone());
        }
        let result = self.persist(next);
        if result.is_ok() {
            self.editing = Editing::None;
        }
        self.show_result(result);
    }

    fn edit_rule(&mut self, index: Option<usize>) {
        let value = index
            .and_then(|i| self.profile.sets.get(i))
            .cloned()
            .unwrap_or_default();
        self.original = index;
        self.confirm_delete = false;
        self.label = TextEdit::new(&value.name);
        self.proxy_domains = TextEdit::new(&value.proxy.join("\n"));
        self.direct_domains = TextEdit::new(&value.direct.join("\n"));
        self.fallback_direct = value.fallback == "direct";
        self.fallback_reject = value.fallback == "reject";
        self.nodes_search = TextEdit::new("");
        self.editing = Editing::Rule;
        self.message.clear();
    }

    fn unique_name(&self, name: &str, providers: bool) -> Result<()> {
        ensure!(
            !name.is_empty()
                && name.chars().count() <= 48
                && name != "应用全局"
                && !name.chars().any(char::is_control),
            "名称须为 1 至 48 个有效字符。"
        );
        let names: Vec<_> = if providers {
            self.profile
                .providers
                .iter()
                .map(|p| p.name.as_str())
                .collect()
        } else {
            self.profile.sets.iter().map(|s| s.name.as_str()).collect()
        };
        ensure!(
            !names
                .into_iter()
                .enumerate()
                .any(|(i, n)| Some(i) != self.original && n.eq_ignore_ascii_case(name)),
            "这个名称已存在。"
        );
        Ok(())
    }

    fn save_rule(&mut self) -> Result<()> {
        let name = self.label.text.trim().to_owned();
        self.unique_name(&name, false)?;
        let proxy = profile::domains(&self.proxy_domains.text)?;
        let direct = profile::domains(&self.direct_domains.text)?;
        ensure!(
            !proxy.iter().any(|name| direct.contains(name)),
            "相同域名不能同时代理和直连。"
        );
        let value = RuleSet {
            name: name.clone(),
            proxy,
            direct,
            imported: self
                .original
                .and_then(|i| self.profile.sets[i].imported.clone()),
            fallback: if self.fallback_reject {
                "reject"
            } else if self.fallback_direct {
                "direct"
            } else {
                "proxy"
            }
            .into(),
        };
        let mut next = self.profile.clone();
        if let Some(index) = self.original {
            let old = std::mem::replace(&mut next.sets[index], value).name;
            for app in &mut next.apps {
                if app.rule_set.as_deref() == Some(&old) {
                    app.rule_set = Some(name.clone());
                }
            }
        } else {
            next.sets.push(value);
        }
        self.persist(next)?;
        self.editing = Editing::None;
        Ok(())
    }

    fn edit_source(&mut self, index: Option<usize>) {
        self.original = index;
        self.confirm_delete = false;
        self.nodes_search = TextEdit::new("");
        self.draft_source = index
            .and_then(|i| self.profile.providers.get(i))
            .cloned()
            .unwrap_or_default();
        self.label = TextEdit::new(&self.draft_source.name);
        self.host = TextEdit::new(&self.draft_source.host);
        self.upstream = TextEdit::new(&self.draft_source.upstream.to_string());
        self.url = SecretInput::new("");
        self.editing = Editing::Source;
        self.message.clear();
    }

    fn save_source(&mut self) -> Result<()> {
        let mut p = self.draft_source.clone();
        p.name = self.label.text.trim().to_owned();
        if p.source == "socks" {
            p.host = self.host.text.trim().to_owned();
            ensure!(
                !p.host.is_empty() && !p.host.chars().any(char::is_whitespace),
                "请填写 SOCKS5 主机。"
            );
            p.upstream = self
                .upstream
                .text
                .trim()
                .parse()
                .context("请填写 1 至 65535 的 SOCKS5 端口")?;
            ensure!(p.upstream > 0, "端口必须大于零。");
            p.default = None;
            p.labels.clear();
            p.catalog = None;
            p.secret.clear();
            if p.name.is_empty() {
                p.name = p.host.clone();
            }
            self.unique_name(&p.name, true)?;
            p.quota = None;
            p.refreshed = 0;
            return self.write_source(self.original, p, None);
        }

        let secret = self.url.take_secret();
        let entered = secret.expose_secret(|s| s.trim().to_owned());
        let link = if p.source == "url" {
            let raw = if !entered.is_empty() {
                entered
            } else {
                vault::open_text(&p.secret).context("请粘贴 HTTPS 订阅链接")?
            };
            let url = reqwest::Url::parse(&raw).context("订阅链接无效")?;
            ensure!(
                url.scheme() == "https" && url.host_str().is_some(),
                "请输入有效的 HTTPS 订阅链接。"
            );
            if p.name.is_empty() {
                p.name = url.host_str().unwrap_or_default().to_owned();
            }
            Some(raw)
        } else {
            ensure!(Path::new(&p.file_name).is_file(), "请选择订阅文件。");
            if p.name.is_empty() {
                p.name = Path::new(&p.file_name)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
            }
            None
        };
        self.unique_name(&p.name, true)?;
        let index = self.original;
        self.job(
            "正在读取订阅…",
            move || engine::import(p, link),
            move |s, (imported, rules), _| s.write_source(index, imported, rules),
        );
        Ok(())
    }

    fn refresh_provider(&mut self, i: usize) {
        let p = self.profile.providers[i].clone();
        self.job(
            "正在刷新订阅…",
            move || {
                let link = if p.source == "url" {
                    Some(vault::open_text(&p.secret)?)
                } else {
                    None
                };
                engine::import(p, link)
            },
            move |s, (p, rules), _| s.write_source(Some(i), p, rules),
        );
    }

    fn write_source(
        &mut self,
        index: Option<usize>,
        value: Provider,
        rules: Option<subscription::ClashRules>,
    ) -> Result<()> {
        value.validate_selectors()?;
        self.nodes.reset();
        let mut next = self.profile.clone();
        let skipped = rules.as_ref().map_or(0, |r| r.skipped);
        let old = index.map(|i| self.profile.providers[i].name.as_str());
        if value.source == "socks" {
            if let Some(name) = old {
                next.detach_rules(name);
            }
        } else {
            next.update_rules(old, &value.name, rules);
        }
        if let Some(i) = index {
            let old = next.providers[i].name.clone();
            for app in next.apps.iter_mut().filter(|a| a.provider == old) {
                if let Some(node) = &app.node {
                    ensure!(
                        value.labels.contains(node),
                        "新版订阅缺少应用正在使用的节点，请先调整应用设置。"
                    );
                }
                app.provider = value.name.clone();
            }
            next.providers[i] = value;
        } else {
            next.providers.push(value);
        }
        self.persist(next)?;
        if skipped > 0 {
            self.note(format!("已保存订阅，跳过 {skipped} 条不支持的规则。"));
        }
        self.editing = Editing::None;
        Ok(())
    }

    fn prepare_cores(&mut self) {
        if self.stop.is_some() {
            self.note("请先停止代理。");
            return;
        }
        let root = self.root.clone();
        let need_core = !self.profile.core.is_file();
        let need_filter =
            self.profile.requires_filter() && !download::has_filter(&self.profile.filter);
        self.job(
            "正在从官方发布下载并校验内核…",
            move || {
                let core = need_core.then(|| download::mihomo(&root)).transpose()?;
                let filter = need_filter
                    .then(|| download::proxifyre(&root))
                    .transpose()?;
                Ok((core, filter))
            },
            |s, (core, filter), _| {
                let mut next = s.profile.clone();
                if let Some(path) = core {
                    next.core = path;
                }
                if let Some(path) = filter {
                    next.filter = path;
                }
                s.persist(next)?;
                s.note("内核已配置。");
                Ok(())
            },
        );
    }

    fn install_driver(&mut self) {
        if self.stop.is_some() {
            self.note("请先停止代理。");
            return;
        }
        if windows::driver_installed() {
            self.missing = download::missing(&self.profile);
            return;
        }
        self.job(
            "正在准备官方驱动安装器。安装期间网络可能短暂重连。",
            download::driver,
            |s, exit, _| {
                s.driver_restart = matches!(exit, 3010 | 1641);
                match exit {
                    0 if windows::driver_installed() => s.note("Windows Packet Filter 已安装。"),
                    0 | 3010 | 1641 => s.note("安装器已结束。如果驱动尚不可用，请重启 Windows。"),
                    1602 => s.note("已取消驱动安装。"),
                    n => s.note(format!("驱动安装未完成（{n}）。")),
                }
                Ok(())
            },
        );
    }

    fn check_update(&mut self) {
        if !STABLE || self.checking_update || self.busy || self.install_after_stop.is_some() {
            return;
        }
        let Some(handle) = self.app.clone() else {
            return;
        };
        self.checking_update = true;
        let using_proxy = self.ready;
        self.update_text = "正在检查 GitHub 正式版…".into();
        let root = self.root.clone();
        thread::spawn(move || {
            let result = download::latest().map(|available| {
                let cached = available
                    .as_ref()
                    .and_then(|update| download::cached_update(&root, update));
                (available, cached)
            });
            handle.update(move |s, _| {
                s.checking_update = false;
                match result {
                    Ok((available, cached)) => {
                        s.update_text = match &available {
                            Some(u) if cached.is_some() => format!("已下载并校验 {}。", u.tag),
                            Some(u) => format!("发现新版 {}", u.tag),
                            None => "已是最新正式版。".into(),
                        };
                        s.retry_update = false;
                        s.update = available;
                        s.downloaded = cached;
                    }
                    Err(_) => {
                        s.update_text = "无法连接 GitHub，请稍后重试。".into();
                        s.retry_update = !using_proxy;
                        if s.ready && !using_proxy && !s.root.join("manual-updates").exists() {
                            s.check_update();
                        }
                    }
                }
            });
        });
    }

    fn download_update(&mut self) {
        let Some(update) = self.update.clone() else {
            return;
        };
        let root = self.root.clone();
        let requested = update.clone();
        self.job(
            "正在下载并校验正式版安装包…",
            move || download::stage_update(&root, &update),
            move |s, path, _| {
                if s.update.as_ref() == Some(&requested) {
                    s.downloaded = Some(path);
                    s.update_text = format!("已下载并校验 {}。", requested.tag);
                }
                Ok(())
            },
        );
    }

    fn install_update(&mut self) {
        if self.busy || self.install_after_stop.is_some() {
            return;
        }
        let (Some(path), Some(update)) = (self.downloaded.clone(), self.update.clone()) else {
            return;
        };
        let Some(handle) = self.app.clone() else {
            return;
        };
        self.busy = true;
        self.note("正在重新校验下载的安装包…");
        let root = self.root.clone();
        let worker_managed_here = self.stop.is_some() || self.stopping;
        // If the UI controls the worker, its exit event drives the handoff.
        // A foreground CLI session has its own lease and can be asked to stop.
        thread::spawn(move || {
            let verified = download::verify_update(path, &update);
            let cache_valid = verified.is_ok();
            let task = verified.and_then(|installer| {
                if !worker_managed_here && session::request_stop(&root)? {
                    let deadline = std::time::Instant::now() + Duration::from_secs(12);
                    while session::read(&root)?.is_some() {
                        ensure!(
                            std::time::Instant::now() < deadline,
                            "代理还未停止，请稍后重试安装"
                        );
                        thread::sleep(Duration::from_millis(150));
                    }
                }
                Ok(installer)
            });
            handle.update(move |s, tx| {
                s.busy = false;
                match task {
                    Ok(installer) => s.queue_install(installer, tx),
                    Err(error) => {
                        if !cache_valid && s.update.as_ref() == Some(&update) {
                            s.downloaded = None;
                            s.update_text = "安装包需要重新下载。".into();
                        }
                        s.note(format!("{error:#}"));
                    }
                }
            });
        });
    }

    fn queue_install(&mut self, installer: download::VerifiedUpdate, tx: &mut Tx) {
        if self.stop.is_some() || self.stopping {
            self.resume = false;
            self.install_after_stop = Some(installer);
            self.stop(false);
            self.update_text = "正在停止代理，结束后会打开 Windows 安装器。".into();
        } else {
            self.finish_install(installer, tx);
        }
    }

    fn finish_install(&mut self, installer: download::VerifiedUpdate, tx: &mut Tx) {
        match windows::run_msi(&installer.path, false) {
            Ok(_) => tx.quit(),
            Err(error) => {
                self.update_text = "安装器未启动，请重试。".into();
                self.note(format!("无法打开 Windows 安装器 · {error:#}"));
            }
        }
    }
}

fn launch() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let elevated_start = args.first().is_some_and(|x| x == "--start-as-admin");
    let elevated = elevated_start || args.first().is_some_and(|x| x == "--open-as-admin");
    if elevated {
        ensure!(
            windows::admin() && args.get(1) == Some(&windows::user_sid()?),
            "请使用同一 Windows 账户的管理员授权。"
        );
    }
    let _instance = windows::instance(CHANNEL, elevated)?;
    let root = Profile::root(CHANNEL)?;
    let (profile, changes) = Profile::load_with_changes(&root)?;
    let elevate_on_open = root.join("admin-on-open").is_file();
    let request_admin = elevate_on_open && !profile.local && !windows::admin();
    if request_admin
        && windows::shell(
            std::env::current_exe()?,
            &format!("--open-as-admin {}", windows::user_sid()?),
            true,
            false,
        )
        .is_ok()
    {
        return Ok(());
    }
    rune::set_app_icon_resource(1);
    let app = App::new(AppSpec {
        min_size: Some((940.0, 590.0)),
        ..AppSpec::new(CHANNEL, (1080.0, 720.0), State::default, ui::view)
    })
    .on_close_request(|s, tx| {
        s.url = SecretInput::new("");
        if s.tray {
            CloseResponse::Close
        } else {
            s.stop(false);
            tx.quit();
            CloseResponse::Defer
        }
    });
    let handle = app.handle();
    let tray_handle = handle.clone();
    let tray = Tray::new(
        TraySpec::new(
            if STABLE {
                "io.slyne.desktop"
            } else {
                "io.slyne.dev"
            },
            CHANNEL,
            TrayIcon::rgba(
                32,
                32,
                include_bytes!("../assets/tray-color-32.rgba").to_vec(),
            ),
        )
        .tooltip(CHANNEL)
        .menu(vec![
            TrayItem::action("open", "打开 Slyne"),
            TrayItem::action("stop", "停止代理"),
            TrayItem::Separator,
            TrayItem::action("quit", "退出"),
        ]),
        move |event| match event {
            TrayEvent::Activate { token } => {
                if let Some(token) = token {
                    tray_handle.activate(token);
                } else {
                    tray_handle.open();
                }
            }
            TrayEvent::Menu(action) if action == "open" => {
                tray_handle.open();
            }
            TrayEvent::Menu(action) if action == "stop" => tray_handle.update(|s, _| s.stop(false)),
            TrayEvent::Menu(action) if action == "quit" => tray_handle.update(|s, tx| {
                s.stop(false);
                tx.quit();
            }),
            TrayEvent::HostChanged(shown) => tray_handle.update(move |s, _| s.tray = shown),
            _ => {}
        },
    )
    .ok();
    let tray_exists = tray.is_some();
    let shown = tray.as_ref().and_then(Tray::host_shown).unwrap_or(false);
    let (send, recv) = std::sync::mpsc::sync_channel(1);
    thread::spawn(move || {
        if recv.recv().is_err() {
            return;
        }
        let app = handle.clone();
        let watch_root = root.clone();
        let watch = handle.clone();
        handle.update(move |s, tx| {
            s.profile = profile;
            s.root = root;
            s.elevate_on_open=elevate_on_open;
            if request_admin {s.note("未获得管理员授权，已用普通权限打开。");}
            if !changes.is_empty() {
                s.note(format!("已整理旧配置（{}）。重复应用优先保留启用项中最后添加的设置，首次保存会备份原文件。", changes.join("、")));
            }
            s.base_port = TextEdit::new(&s.profile.port.to_string());
            s.missing = download::missing(&s.profile);
            s.app = Some(app);
            s.load_icons();
            s.tray = shown;
            if STABLE && !s.root.join("manual-updates").exists() {
                s.check_update();
            }
            if elevated_start {
                s.power(tx);
            }
        });
        thread::spawn(move || {
            let _ = windows::watch_profile(&watch_root, || {
                watch.update(|s, _| {
                    s.sync_waiting = true;
                    s.flush_external();
                })
            });
        });
        if STABLE {
            loop {
                thread::sleep(Duration::from_secs(6 * 3600));
                handle.update(|s, _| {
                    if !s.root.join("manual-updates").exists() {
                        s.check_update();
                    }
                });
            }
        }
    });
    let app = if tray_exists {
        app.keep_running().release_gpu_when_closed()
    } else {
        app
    };
    app.args(std::iter::empty())
        .on_ready(move |_| {
            let _ = send.try_send(());
        })
        .run();
    drop(tray);
    Ok(())
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--fixture") => {
            if let Err(error) = stories::present() {
                eprintln!("{error:#}");
                std::process::exit(1);
            }
            return;
        }
        Some("--version") => {
            println!("Slyne Desktop {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--check-update") if STABLE => {
            match download::latest() {
                Ok(next) => println!(
                    "{}",
                    serde_json::json!({"current":env!("CARGO_PKG_VERSION"),"available":next.map(|u|u.tag)})
                ),
                Err(err) => {
                    eprintln!("{err:#}");
                    std::process::exit(1);
                }
            }
            return;
        }
        Some("--status") => {
            if let Err(error) = print_status() {
                eprintln!("{error:#}");
                std::process::exit(1);
            }
            return;
        }
        _ => {}
    }
    if let Err(error) = launch() {
        windows::alert(&format!("{error:#}"));
    }
}

fn print_status() -> Result<()> {
    let root = Profile::root(CHANNEL)?;
    let (profile, changes) = Profile::load_with_changes(&root)?;
    println!(
        "{}",
        serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "channel": CHANNEL,
            "profile_exists": root.join("profile.json").is_file(),
            "apps": profile.apps.len(),
            "migrated_entries": changes.len(),
            "wsl_apps": profile.apps.iter().filter(|app| app.wsl_distribution.is_some()).count(),
            "enabled_apps": profile.apps.iter().filter(|app| app.enabled).count(),
            "providers": profile.providers.len(),
            "rule_sets": profile.sets.len(),
            "mode": if profile.local { "local" } else { "application" },
            "missing_components": download::missing(&profile),
        })
    );
    Ok(())
}
