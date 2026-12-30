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

pub enum Event {
    Ready(Started),
    Ended(Result<()>),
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
    ok: bool,
    catalog: String,
    labels: Vec<String>,
}

pub fn import(mut provider: Provider, link: Option<String>) -> Result<Provider> {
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
    Ok(provider)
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
