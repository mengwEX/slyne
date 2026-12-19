mod allowance;
mod browser;
mod config;
mod desktop;
mod diagnostics;
mod live_nodes;
mod managed_listener;
mod profile_ops;
mod sources;
mod update;

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use config::Settings;
use std::{
    net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream, UdpSocket},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Parser)]
#[command(
    version,
    about = "A direct-by-default split proxy for development tools"
)]
struct Args {
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}
#[derive(Subcommand)]
enum Cmd {
    /// Control the desktop app from a terminal or an agent.
    Desktop {
        #[command(subcommand)]
        action: desktop::Action,
    },
    /// Create an example config without overwriting an existing file.
    Init,
    /// Report whether the configured loopback port is reachable.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Validate the subscription, compiled rules, and Mihomo configuration without changing networking.
    Check {
        #[arg(long)]
        tun: bool,
        #[arg(long)]
        json: bool,
    },
    /// Print a PAC for one expressly configured browser profile, or explain a hostname decision.
    Browser {
        #[command(subcommand)]
        action: BrowserCmd,
    },
    /// Run a loopback listener. Machine-wide process selection is Windows-only and opt-in.
    Run {
        #[arg(long)]
        tun: bool,
        #[arg(long, conflicts_with = "tun")]
        browser_profile: Option<String>,
        /// Enable authenticated diagnostics on this Relay-owned loopback instance.
        #[arg(long, conflicts_with = "tun")]
        diagnostics: bool,
        /// Opt in to in-place switching among currently imported nodes (local proxy only).
        #[arg(long, conflicts_with = "tun")]
        live_nodes: bool,
    },
    /// Run a child process with proxy environment variables; leave the rest of the computer alone.
    Exec {
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
}
#[derive(Subcommand)]
enum BrowserCmd {
    Pac { profile: String },
    Trace { profile: String, hostname: String },
}
fn main() {
    let args = Args::parse();
    if let Cmd::Desktop { action } = args.cmd {
        std::process::exit(desktop::execute(action, args.config));
    }
    let json = matches!(
        args.cmd,
        Cmd::Status { json: true } | Cmd::Check { json: true, .. }
    );
    if let Err(e) = execute(args) {
        if json {
            // Error details may include private local file names. Stable automation output avoids them.
            println!(
                "{}",
                serde_json::json!({"schema":1,"ok":false,"error":"operation_failed"})
            );
        } else {
            eprintln!("{e:#}");
        }
        std::process::exit(1);
    }
}
fn execute(args: Args) -> Result<()> {
    execute_with(args, None)
}
fn execute_with(args: Args, mut managed: Option<&mut managed_listener::Host<'_>>) -> Result<()> {
    let config_path = args.config.unwrap_or_else(|| PathBuf::from("relay.toml"));
    if matches!(args.cmd, Cmd::Init) {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&config_path)
            .context("无法创建配置；已有文件不会被覆盖")?;
        file.write_all(include_bytes!("../relay.example.toml"))?;
        println!("已创建 {}。请先配置 Mihomo 和订阅。", config_path.display());
        return Ok(());
    }
    let file = match std::fs::read_to_string(&config_path) {
        Ok(raw) => raw,
        Err(e)
            if e.kind() == std::io::ErrorKind::NotFound
                && managed.is_some()
                && sources::configured(&config_path)? =>
        {
            String::new()
        }
        Err(e) => return Err(e).context("未读取到 relay.toml；先运行 relay-rs init"),
    };
    let mut settings: Settings = toml::from_str(&file)
        .map_err(|_| anyhow::anyhow!("relay.toml 无法解析，请检查键名、引号和数组"))?;
    let ingress_port = managed.as_ref().and_then(|h| h.ingress_port());
    let scope = managed.as_ref().map_or(managed_listener::Scope::Local, |h| h.scope());
    if let Some(port) = ingress_port {
        ensure!(port >= 1024, "invalid_proxy_ingress_port");
        ensure!(port != settings.port, "proxy_ingress_requires_distinct_port");
        settings.port = port;
    }
    if let Cmd::Browser { action } = &args.cmd {
        let (profile, hostname) = match action {
            BrowserCmd::Pac { profile } => (profile, None),
            BrowserCmd::Trace { profile, hostname } => (profile, Some(hostname)),
        };
        let policy = settings.browser_profiles.get(profile).context("unknown browser profile")?;
        if let Some(hostname) = hostname {
            let trace = policy.trace_configured(profile, hostname, settings.select_node, &config_path)?;
            println!("{trace}");
        } else {
            print!("{}", policy.pac(settings.port)?);
        }
        return Ok(());
    }
    let socket = SocketAddrV4::new(Ipv4Addr::LOCALHOST, settings.port);
    if let Cmd::Status { json } = args.cmd {
        let reachable =
            TcpStream::connect_timeout(&socket.into(), Duration::from_millis(300)).is_ok();
        if json {
            println!(
                "{}",
                serde_json::json!({"schema":1,"ok":true,"host":"127.0.0.1","port":settings.port,
                "listener_reachable":reachable,"listener_identity_verified":false})
            );
        } else {
            println!(
                "{socket}：{}（仅检查端口，不证明进程身份）",
                if reachable { "可连接" } else { "未监听" }
            );
        }
        return Ok(());
    }
    if let Cmd::Exec { command } = args.cmd {
        TcpStream::connect_timeout(&socket.into(), Duration::from_secs(1))
            .context("本地代理没启动，请先运行 relay-rs run")?;
        let proxy = format!("http://{socket}");
        let mut child = Command::new(&command[0]);
        child.args(&command[1..]);
        for key in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
        ] {
            child.env(key, &proxy);
        }
        for key in ["NO_PROXY", "no_proxy"] {
            child.env(key, "localhost,127.0.0.1,::1");
        }
        std::process::exit(
            child
                .status()
                .context("无法启动指定程序")?
                .code()
                .unwrap_or(1),
        );
    }
    let (tun, check, json, profile, observe, live_switch) = match args.cmd {
        Cmd::Check { tun, json } => (tun, true, json, None, false, false),
        Cmd::Run { tun, browser_profile, diagnostics, live_nodes } => (tun, false, false, browser_profile, diagnostics, live_nodes),
        _ => unreachable!(),
    };
    ensure!(!tun || check || cfg!(windows), "TUN 运行只在 Windows 开放");
    if !check {
        drop(TcpListener::bind(socket).context("监听端口已占用，请更换 relay.toml 的 port")?);
        if ingress_port.is_some() {
            // Never advertise a TCP-only startup just because its UDP port was occupied.
            drop(UdpSocket::bind(socket).context("proxy_ingress_udp_port_busy")?);
        }
    }
    let (nodes, skipped, roster) = if live_switch {
        let (nodes, picked, roster) = sources::live_snapshot(&config_path)?;
        settings.select_node = picked;
        (nodes, 0, Some(roster))
    } else {
        match sources::effective_node(&config_path)? {
            Some(node) => {
                settings.select_node = 1;
                (vec![node], 0, None)
            }
            None => {
                let (nodes, skipped) = if ingress_port.is_some() {
                    config::load_nodes_for_proxy_ingress(&settings)?
                } else {
                    config::load_nodes(&settings)?
                };
                (nodes, skipped, None)
            }
        }
    };
    let len = nodes.len();
    let profile = profile
        .as_deref()
        .map(|name| {
            settings
                .browser_profiles
                .get(name)
                .context("unknown browser profile")
        })
        .transpose()?;
    if let Some(h) = managed.as_mut() {
        h.accept_profile(profile)?;
    }
    let mut yaml = match (ingress_port, profile) {
        (Some(_), None) => config::generate_for_proxy_ingress(&settings, nodes)?,
        (None, Some(profile)) => config::generate_for_browser(&settings, nodes, tun, Some(profile))?,
        (None, None) => config::generate(&settings, nodes, tun)?,
        _ => anyhow::bail!("invalid_proxy_ingress_scope"),
    };
    if roster.is_some() {
        yaml = live_nodes::config(yaml)?;
    }
    let diagnostics = (observe || roster.is_some())
        .then(|| diagnostics::Session::prepare(&config_path, &mut yaml, observe, roster, scope)).transpose()?;
    let dir = tempfile::Builder::new().prefix("relay-rs-").tempdir()?;
    let cfg = dir.path().join("relay-generated.yaml");
    std::fs::write(&cfg, yaml)?;
    let mut core = Command::new(&settings.core);
    core.arg("-d").arg(dir.path()).arg("-f").arg(&cfg);
    let mut validator = Command::new(&settings.core);
    validator
        .arg("-d")
        .arg(dir.path())
        .arg("-f")
        .arg(&cfg)
        .arg("-t")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if managed.is_some() {
        managed_listener::bind_child(&mut core)?;
        managed_listener::bind_child(&mut validator)?;
    }
    let mut validator_child = validator
        .spawn()
        .context("无法运行 Mihomo；请在 relay.toml 配置可信的 core 路径")?;
    let since = Instant::now();
    let status = loop {
        if let Some(s) = validator_child.try_wait()? {
            break s;
        }
        if managed
            .as_ref()
            .is_some_and(|h| h.cancelled() || since.elapsed() > Duration::from_secs(12))
        {
            let _ = validator_child.kill();
            let _ = validator_child.wait();
            anyhow::bail!("listener_validation_aborted");
        }
        thread::sleep(Duration::from_millis(50));
    };
    ensure!(
        status.success(),
        "Mihomo 拒绝生成的配置。检查内核版本、节点协议和可选地域规则数据；为保护节点凭据，未打印内核日志。"
    );
    if json {
        println!(
            "{}",
            serde_json::json!({"schema":1,"ok":true,"nodes":len,"skipped":skipped,
            "mode":if tun {"tun"} else {"loopback"},"unmatched":"direct","port":settings.port})
        );
    } else if ingress_port.is_some() {
        println!("专用代理入口配置通过：代理不可用时拒绝。");
    } else {
        println!("配置通过：{len} 个节点，跳过 {skipped} 个不支持的项；未知流量直连。");
    }
    if check {
        return Ok(());
    }
    if tun {
        eprintln!("TUN 已显式选择：会接管系统流量并按规则分流。请勿与 Clash TUN 同时运行。");
    }
    let stopping = Arc::new(AtomicBool::new(false));
    let signal = stopping.clone();
    // CREATE_NO_WINDOW hosts have no console control handler; their authenticated
    // per-session stop marker and owned child handle provide shutdown instead.
    if managed.is_none() || cfg!(unix) {
        ctrlc::set_handler(move || signal.store(true, Ordering::SeqCst))?;
    }
    // Engine logs can include raw browser destinations, node endpoints and local
    // paths even on a normal upstream refusal. Never forward them by default.
    // Explicit desktop diagnostics expose only redacted, scoped observations.
    core.stdout(Stdio::null()).stderr(Stdio::null());
    if managed.as_ref().is_some_and(|h| h.cancelled()) {
        anyhow::bail!("listener_cancelled")
    }
    let mut child = core.spawn().context("无法启动 Mihomo")?;
    let start = Instant::now();
    while TcpStream::connect_timeout(&socket.into(), Duration::from_millis(100)).is_err() {
        if child.try_wait()?.is_some() {
            anyhow::bail!("Mihomo 启动后退出");
        }
        if start.elapsed() > Duration::from_secs(15)
            || stopping.load(Ordering::SeqCst)
            || managed.as_ref().is_some_and(|h| h.cancelled())
        {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("监听未能启动");
        }
        thread::sleep(Duration::from_millis(80));
    }
    if let Some(session) = &diagnostics {
        if let Err(err) = session
            .publish_when_ready()
            .and_then(|()| match managed.as_mut() {
                Some(h) => h.ready(settings.port, session.id()),
                None => Ok(()),
            })
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
    }
    println!("代理监听 http://{socket}；Ctrl+C 停止。");
    let mut stop_at = None;
    let mut next_control = Instant::now();
    loop {
        if managed.is_some() && Instant::now() >= next_control {
            next_control = Instant::now() + Duration::from_millis(350);
            if stopping.load(Ordering::SeqCst) || managed.as_ref().is_some_and(|h| h.cancelled()) {
                if child.try_wait()?.is_none() {
                    child.kill()?;
                }
                let _ = child.wait()?;
                return Ok(());
            }
        }
        if let Some(state) = child.try_wait()? {
            ensure!(
                state.success() || stopping.load(Ordering::SeqCst),
                "Mihomo 意外退出"
            );
            return Ok(());
        }
        if stopping.load(Ordering::SeqCst)
            && stop_at.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(5)
        {
            child.kill()?;
            let _ = child.wait();
            return Ok(());
        }
        thread::sleep(Duration::from_millis(150));
    }
}
