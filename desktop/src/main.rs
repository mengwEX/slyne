#![windows_subsystem = "windows"]

mod download;
mod engine;
mod profile;
mod ui;
#[path = "../../src/vault.rs"]
#[allow(dead_code)]
mod vault;
mod windows;

use anyhow::{Context, Result, ensure};
use engine::Event;
use profile::{AppRule, CHANNEL, Profile, Provider, RuleSet, STABLE};
use rune::{
    App, AppHandle, AppSpec, CloseResponse, FileDialogOptions, SecretInput, TextEdit, Tray,
    TrayEvent, TrayIcon, TrayItem, TraySpec, Tx,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::ChildStdin,
    thread,
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Apps,
    Sources,
    Rules,
    Setup,
}
#[derive(Clone, Copy, PartialEq, Eq)]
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
    search: TextEdit,
    inventory: Vec<String>,
    base_port: TextEdit,
    missing: Vec<&'static str>,
    busy: bool,
    tray: bool,
    ready: bool,
    stopping: bool,
    pending: bool,
    resume: bool,
    stop: Option<ChildStdin>,
    filter_guard: Option<windows::Handle>,
    ports: HashMap<String, u16>,
    app: Option<AppHandle<Self>>,
    checking_update: bool,
    update: Option<download::Update>,
    downloaded: Option<PathBuf>,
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
            search: TextEdit::new(""),
            inventory: vec![],
            base_port: TextEdit::new(""),
            missing: vec![],
            busy: false,
            tray: false,
            ready: false,
            stopping: false,
            pending: false,
            resume: false,
            stop: None,
            filter_guard: None,
            ports: HashMap::new(),
            app: None,
            checking_update: false,
            update: None,
            downloaded: None,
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
        self.page = page;
        self.editing = Editing::None;
        self.url = SecretInput::new("");
        self.message.clear();
        if page == Page::Setup {
            self.missing = download::missing(&self.profile);
        }
    }

    fn persist(&mut self, next: Profile) -> Result<()> {
        next.save(&self.root)?;
        self.profile = next;
        if self.stop.is_some() {
            self.pending = true;
            if !self.profile.apps.iter().any(|a| a.enabled) {
                self.stop(false);
            }
        }
        Ok(())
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
                if state.page == Page::Setup {
                    state.missing = download::missing(&state.profile);
                }
            });
        });
    }

    fn start(&mut self, tx: &mut Tx) -> Result<()> {
        if self.root.as_os_str().is_empty() || self.busy || self.stopping || self.stop.is_some() {
            return Ok(());
        }
        ensure!(
            self.profile.apps.iter().any(|a| a.enabled),
            "请先添加并启用一个应用。"
        );
        self.missing = download::missing(&self.profile);
        if !self.missing.is_empty() || (!self.profile.local && self.driver_restart) {
            self.page(Page::Setup);
            self.note(if self.driver_restart {
                "驱动已安装，重启 Windows 后可启动接管。".to_owned()
            } else {
                format!("启动前请准备 {}。", self.missing.join("、"))
            });
            return Ok(());
        }
        if !self.profile.local && !windows::admin() {
            windows::shell(
                std::env::current_exe()?,
                &format!("--start-as-admin {}", windows::user_sid()?),
                true,
                false,
            )
            .context("按应用接管需要当前账户的管理员授权")?;
            tx.quit();
            return Ok(());
        }
        let guard = if self.profile.local {
            None
        } else {
            Some(
                windows::instance("Slyne.PacketFilter", false)
                    .context("另一个 Slyne 实例正在使用过滤器")?,
            )
        };
        let handle = self.app.clone().context("界面正在初始化")?;
        self.stop = Some(engine::start(&self.profile, move |event| {
            handle.update(move |s, tx| s.engine_event(event, tx));
        })?);
        self.filter_guard = guard;
        self.note("正在启动代理…");
        Ok(())
    }

    fn engine_event(&mut self, event: Event, tx: &mut Tx) {
        match event {
            Event::Ready(r) if !self.stopping => {
                self.ready = true;
                self.ports = r
                    .listeners
                    .into_iter()
                    .flat_map(|l| l.apps.into_iter().map(move |p| (p, l.port)))
                    .collect();
                self.message.clear();
            }
            Event::Ready(_) => {}
            Event::Ended(result) => {
                drop(self.stop.take());
                drop(self.filter_guard.take());
                self.ready = false;
                self.pending = false;
                self.ports.clear();
                if self.stopping {
                    self.message.clear();
                } else {
                    self.show_result(result);
                }
                self.stopping = false;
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
            self.note("正在停止代理…");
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
                let full = path.to_str().context("无法读取应用路径")?.to_owned();
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                ensure!(
                    ![
                        "slyne.exe",
                        "slyne.desktop.exe",
                        "slyne-desktop.exe",
                        "proxifyre.exe",
                        "svchost.exe"
                    ]
                    .contains(&name.as_str())
                        && !name.starts_with("mihomo")
                        && !full.starts_with(r"\\"),
                    "请选择可单独接管的本机应用。"
                );
                ensure!(
                    !self
                        .profile
                        .apps
                        .iter()
                        .any(|a| a.path.eq_ignore_ascii_case(&full)),
                    "该应用已在列表中。"
                );
                let first = self.profile.providers.first().context("请先添加代理商。")?;
                self.draft_app = AppRule {
                    path: full,
                    provider: first.name.clone(),
                    node: first.default.clone(),
                    ..Default::default()
                };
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

    fn edit_app(&mut self, index: usize) {
        self.original = Some(index);
        self.draft_app = self.profile.apps[index].clone();
        self.editing = Editing::App;
        self.message.clear();
    }

    fn select_app(&mut self) {
        if self.profile.providers.is_empty() {
            self.page(Page::Sources);
            self.edit_source(None);
            return;
        }
        self.search = TextEdit::new("");
        self.editing = Editing::PickApp;
        self.job(
            "正在读取运行中的应用…",
            windows::running,
            |s, list, _| {
                s.inventory = list;
                Ok(())
            },
        );
    }

    fn save_app(&mut self) {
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
        self.label = TextEdit::new(&value.name);
        self.proxy_domains = TextEdit::new(&value.proxy.join("\n"));
        self.direct_domains = TextEdit::new(&value.direct.join("\n"));
        self.fallback_direct = value.fallback == "direct";
        self.editing = Editing::Rule;
        self.message.clear();
    }

    fn unique_name(&self, name: &str, providers: bool) -> Result<()> {
        ensure!(
            !name.is_empty() && name != "应用全局" && !name.chars().any(char::is_control),
            "请填写有效的名称。"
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
            fallback: if self.fallback_direct {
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
            return self.write_source(self.original, p);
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
            move |s, imported, _| s.write_source(index, imported),
        );
        Ok(())
    }

    fn write_source(&mut self, index: Option<usize>, value: Provider) -> Result<()> {
        let mut next = self.profile.clone();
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
        let need_filter = !self.profile.local && !download::has_filter(&self.profile.filter);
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
        if !STABLE || self.checking_update {
            return;
        }
        let Some(handle) = self.app.clone() else {
            return;
        };
        self.checking_update = true;
        self.update_text = "正在检查 GitHub 正式版…".into();
        thread::spawn(move || {
            let result = download::latest();
            handle.update(move |s, _| {
                s.checking_update = false;
                match result {
                    Ok(available) => {
                        if s.update.as_ref().map(|u| &u.tag) != available.as_ref().map(|u| &u.tag) {
                            s.downloaded = None;
                        }
                        s.update_text = available.as_ref().map_or_else(
                            || "已是最新正式版。".into(),
                            |u| format!("发现新版 {}", u.tag),
                        );
                        s.update = available;
                    }
                    Err(_) => s.update_text = "无法连接 GitHub 正式版，请稍后重试。".into(),
                }
            });
        });
    }

    fn download_update(&mut self) {
        let Some(update) = self.update.clone() else {
            return;
        };
        let root = self.root.clone();
        self.job(
            "正在下载并校验正式版安装包…",
            move || download::stage_update(&root, &update),
            |s, path, _| {
                s.downloaded = Some(path);
                s.update_text = "已下载。可在方便时退出并安装。".into();
                Ok(())
            },
        );
    }
}

fn launch() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let elevated_start = args.first().is_some_and(|x| x == "--start-as-admin");
    if elevated_start {
        ensure!(
            windows::admin() && args.get(1) == Some(&windows::user_sid()?),
            "请使用同一 Windows 账户的管理员授权。"
        );
    }
    let _instance = windows::instance(CHANNEL, elevated_start)?;
    let root = Profile::root()?;
    let profile = Profile::load(&root)?;
    rune::set_app_icon_resource(1);
    let app = App::new(AppSpec {
        min_size: Some((840.0, 560.0)),
        ..AppSpec::new(CHANNEL, (1040.0, 720.0), State::default, ui::view)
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
        handle.update(move |s, tx| {
            s.profile = profile;
            s.root = root;
            s.base_port = TextEdit::new(&s.profile.port.to_string());
            s.missing = download::missing(&s.profile);
            s.app = Some(app);
            s.tray = shown;
            if STABLE && !s.root.join("manual-updates").exists() {
                s.check_update();
            }
            if elevated_start {
                s.power(tx);
            }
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
        Some("--version") => {
            println!("Slyne Desktop {}", env!("CARGO_PKG_VERSION"));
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
    let root = Profile::root()?;
    let profile = Profile::load(&root)?;
    println!(
        "{}",
        serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "channel": CHANNEL,
            "profile_exists": root.join("profile.json").is_file(),
            "apps": profile.apps.len(),
            "enabled_apps": profile.apps.iter().filter(|app| app.enabled).count(),
            "providers": profile.providers.len(),
            "rule_sets": profile.sets.len(),
            "mode": if profile.local { "local" } else { "application" },
            "missing_components": download::missing(&profile),
        })
    );
    Ok(())
}
