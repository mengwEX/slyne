use crate::{
    profile::{Profile, Provider},
    vault,
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{ChildStdin, Command, Stdio},
    thread,
};

#[derive(Deserialize)]
pub struct Listener {
    pub port: u16,
    pub apps: Vec<String>,
    #[serde(default)]
    pub saved_targets: Vec<String>,
}

#[derive(Deserialize)]
pub struct Started {
    pub ok: bool,
    pub listeners: Vec<Listener>,
}

#[derive(Deserialize, Clone, Copy)]
pub struct Traffic {
    pub up: u64,
    pub down: u64,
    pub sent: u64,
    pub received: u64,
}
#[derive(Deserialize)]
struct Sample {
    traffic: Option<Traffic>,
    switched: Option<bool>,
}

pub type Changes = Vec<(usize, usize, usize)>;

// A switch can only change an already loaded group's selected member.
// Structural changes must still go through explicit reconnect.
pub fn changes(old: &Profile, new: &Profile) -> Option<Changes> {
    let mut comparable = old.clone();
    if old.providers.len() != new.providers.len() || old.apps.len() != new.apps.len() {
        return None;
    }
    for (p, next) in comparable.providers.iter_mut().zip(&new.providers) {
        p.selectors = next.selectors.clone();
        p.default = next.default.clone();
        p.quota = next.quota.clone();
        p.refreshed = next.refreshed;
    }
    let mut changes = vec![];
    for (slot, (app, next)) in comparable.apps.iter_mut().zip(&new.apps).enumerate() {
        app.selector = next.selector.clone();
        app.node = next.node.clone();
        if !next.enabled {
            continue;
        }
        let provider = new.providers.iter().position(|p| p.name == next.provider)?;
        if new.providers[provider].labels.is_empty() {
            continue;
        }
        let resolve = |profile: &Profile| {
            let p = &profile.providers[provider];
            let a = &profile.apps[slot];
            let node = match &a.selector {
                Some(name) => p.selectors.get(name)?,
                None => a.node.as_ref().or(p.default.as_ref())?,
            };
            p.labels.iter().position(|n| n == node)
        };
        let node = resolve(new)?;
        if resolve(old)? != node {
            changes.push((slot, provider, node));
        }
    }
    (comparable == *new).then_some(changes)
}

pub enum Event {
    Switched(bool),
    Traffic(Option<Traffic>),
    Ready(Started),
    Ended(Result<()>),
}

#[derive(Deserialize)]
pub struct Delay {
    pub index: usize,
    pub delay_ms: Option<u64>,
}

pub fn latency(
    provider: &str,
    index: Option<usize>,
    github: bool,
    notify: impl Fn(Result<Option<Delay>>) + Send + 'static,
) -> Result<ChildStdin> {
    let mut cmd = Command::new(cli()?);
    cmd.creation_flags(0x08000000).arg("desktop");
    if !crate::STABLE {
        cmd.arg("--dev");
    }
    cmd.args([
        "latency",
        provider,
        "--stdio",
        "--target",
        if github { "github" } else { "openai" },
    ]);
    if let Some(i) = index {
        cmd.arg("--index").arg((i + 1).to_string());
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let input = child.stdin.take().context("无法启动测速")?;
    let output = BufReader::new(child.stdout.take().context("无法读取延迟")?);
    thread::spawn(move || {
        for line in output.lines().map_while(|l| l.ok()) {
            if let Ok(d) = serde_json::from_str::<Delay>(&line) {
                notify(Ok(Some(d)));
            }
        }
        if child.wait().is_ok_and(|s| s.success()) {
            notify(Ok(None));
        } else {
            notify(Err(anyhow::anyhow!("无法测量延迟，请检查内核与节点配置。")));
        }
    });
    Ok(input)
}

fn cli() -> Result<PathBuf> {
    let file = std::env::current_exe()?.with_file_name("slyne.exe");
    ensure!(file.is_file(), "安装目录缺少配套的 slyne.exe");
    Ok(file)
}

fn run_command(config: &Path) -> Result<Command> {
    let exe = cli()?;
    let mut cmd = Command::new(exe);
    cmd.arg("--config").arg(config).creation_flags(0x08000000);
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("SLYNE_SUBSCRIPTION_")
        {
            cmd.env_remove(key);
        }
    }
    Ok(cmd)
}

fn settings_file(settings: &serde_json::Value) -> Result<tempfile::NamedTempFile> {
    let mut file = tempfile::Builder::new()
        .prefix("slyne-")
        .suffix(".json")
        .tempfile()?;
    serde_json::to_writer(file.as_file_mut(), settings)?;
    file.as_file_mut().flush()?;
    Ok(file)
}

pub fn start(profile: &Profile, event: impl Fn(Event) + Send + 'static) -> Result<ChildStdin> {
    let config = settings_file(&profile.engine_json())?;
    let mut command = run_command(config.path())?;
    command.args([
        "run",
        "--stdio",
        "--traffic",
        "--desktop-session",
        if crate::STABLE { "stable" } else { "dev" },
    ]);
    if profile.local {
        command.arg("--local");
    }
    let mut worker = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let control = worker.stdin.take().context("无法建立代理控制通道")?;
    let mut output = BufReader::new(worker.stdout.take().context("无法读取代理状态")?);
    let errors = worker.stderr.take().context("无法读取代理日志")?;
    thread::spawn(move || {
        let logs = thread::spawn(move || {
            let mut report = Vec::new();
            let _ = errors.take(65536).read_to_end(&mut report);
            String::from_utf8_lossy(&report).trim().to_owned()
        });
        let mut first = String::new();
        let ready = output
            .read_line(&mut first)
            .ok()
            .filter(|n| *n > 0)
            .and_then(|_| serde_json::from_str::<Started>(&first).ok())
            .filter(|r| r.ok);
        let did_start = ready.is_some();
        if let Some(report) = ready {
            event(Event::Ready(report));
        }
        drop(config);
        for line in output.lines().map_while(|r| r.ok()) {
            if let Ok(sample) = serde_json::from_str::<Sample>(&line) {
                if let Some(ok) = sample.switched {
                    event(Event::Switched(ok));
                } else {
                    event(Event::Traffic(sample.traffic));
                }
            }
        }
        let status = worker.wait();
        let message = logs.join().unwrap_or_default();
        event(Event::Ended(status.map_err(Into::into).and_then(
            |status| {
                if status.success() && did_start {
                    Ok(())
                } else if message.is_empty() {
                    anyhow::bail!("代理未能启动，或在运行中退出。")
                } else {
                    anyhow::bail!("{message}")
                }
            },
        )));
    });
    Ok(control)
}

#[derive(Deserialize)]
struct ImportReport {
    metadata: crate::subscription::Subscription,
    ok: bool,
    catalog: String,
    labels: Vec<String>,
}

pub fn import(
    mut provider: Provider,
    link: Option<String>,
) -> Result<(Provider, Option<crate::subscription::ClashRules>)> {
    provider.catalog = None;
    let mut source = provider.config(0);
    if link.is_some() {
        let via = crate::session::proxy(&Profile::root(crate::CHANNEL)?)
            .or_else(crate::windows::internet_proxy);
        source["bootstrap_proxy"] = json!(via);
    }
    let file = settings_file(&json!({"providers": [source]}))?;
    let mut command = run_command(file.path())?;
    if let Some(link) = &link {
        command.env("SLYNE_SUBSCRIPTION_0", link);
    }
    let result = command.args(["nodes", "--import"]).output()?;
    ensure!(
        result.status.success(),
        "未能导入订阅。请检查链接、文件格式和网络。"
    );
    let report: ImportReport =
        serde_json::from_slice(&result.stdout).context("无法读取内核返回的节点列表")?;
    ensure!(report.ok && !report.labels.is_empty(), "未识别到可用节点。");
    let previous = provider
        .default
        .take()
        .filter(|n| report.labels.contains(n));
    provider.default = previous.or_else(|| report.labels.first().cloned());
    provider.labels = report.labels;
    provider.catalog = Some(report.catalog);
    if let Some(link) = link {
        provider.secret = vault::seal_text(&link)?;
    }
    provider.quota = report.metadata.quota;
    provider.refreshed = report.metadata.refreshed;
    Ok((provider, report.metadata.rules))
}

pub fn launch(path: &str, port: u16, root: &Path) -> Result<()> {
    let name = Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let proxy = format!("http://127.0.0.1:{port}");
    let mut cmd = Command::new(path);
    if let Some(parent) = Path::new(path).parent() {
        cmd.current_dir(parent);
    }
    if ["chrome", "msedge", "brave", "vivaldi"].contains(&name.to_ascii_lowercase().as_str()) {
        let dir = root.join("Browsers").join(format!("{name}-{port}"));
        cmd.arg(format!("--user-data-dir={}", dir.display()))
            .arg(format!("--proxy-server={proxy}"))
            .arg("--disable-quic");
    } else {
        cmd.envs(["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"].map(|key| (key, &proxy)))
            .env("NO_PROXY", "localhost,127.0.0.1,::1");
    }
    cmd.spawn()?;
    Ok(())
}
