mod clash;
mod config;
#[cfg(windows)]
mod desktop_cli;
mod import;
#[cfg(windows)]
mod inventory;
#[cfg(windows)]
mod latency;
mod nodes;
#[cfg(windows)]
mod profile;
mod runtime;
#[cfg(windows)]
mod session;
mod subscription;
mod targets;
mod traffic;
mod vault;
#[cfg(windows)]
mod wsl;
#[cfg(windows)]
mod wsl_owner;

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use config::{Plan, Settings};
use serde_json::json;
use std::{
    io::Write,
    net::{Ipv4Addr, SocketAddrV4, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

#[derive(Parser)]
#[command(version, about = "Slyne · 按应用选择代理，域名规则仅在应用内生效")]
struct Args {
    #[arg(long, global = true, default_value = "slyne.toml")]
    config: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Read and manage the Windows desktop profile and its proxy session.
    #[cfg(windows)]
    Desktop(desktop_cli::Desktop),
    #[cfg(windows)]
    #[command(hide = true)]
    FilterHost {
        #[arg(long)]
        limited: bool,
    },
    /// Create a blank configuration without overwriting a file.
    Init,
    /// Probe configured ports without reading subscriptions.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Print local port assignments. Does not contact the network.
    Plan,
    /// Count usable nodes without printing credentials.
    Nodes {
        /// Return an account-protected catalog and node labels for the desktop.
        #[arg(long)]
        import: bool,
    },
    /// Validate configuration without starting any listeners or drivers.
    Check {
        #[arg(long)]
        local: bool,
        #[arg(long)]
        json: bool,
    },
    /// Start application routing. Use --local for explicit client proxies only.
    Run {
        #[arg(long)]
        local: bool,
        /// Emit aggregate speed and byte counters after readiness.
        #[arg(long, requires = "stdio")]
        traffic: bool,
        /// Emit readiness as JSON. Stop on stdin EOF or newline.
        #[arg(long)]
        stdio: bool,
        #[cfg(windows)]
        #[arg(long, hide = true, value_enum)]
        desktop_session: Option<desktop_cli::Channel>,
    },
    /// Start an enabled executable with its own proxy environment.
    Exec {
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
}

fn main() {
    let args = Args::parse();
    #[cfg(windows)]
    if let Cmd::Desktop(desktop) = args.cmd {
        if let Err(error) = desktop_cli::execute(desktop) {
            println!(
                "{}",
                json!({"schema":1,"ok":false,"error":format!("{error:#}")})
            );
            std::process::exit(1);
        }
        return;
    }
    let json = matches!(
        args.cmd,
        Cmd::Check { json: true, .. }
            | Cmd::Status { json: true }
            | Cmd::Plan
            | Cmd::Nodes { import: false }
    );
    if let Err(e) = execute(args) {
        if json {
            println!(
                "{}",
                json!({"schema":2,"ok":false,"error":"operation_failed"})
            );
        } else {
            eprintln!("{e:#}");
        }
        std::process::exit(1);
    }
}

fn execute(args: Args) -> Result<()> {
    #[cfg(windows)]
    if let Cmd::FilterHost { limited } = args.cmd {
        return runtime::host(limited);
    }
    let is_json = args.config.extension().is_some_and(|e| e == "json");
    if matches!(args.cmd, Cmd::Init) {
        let mut f = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&args.config)
            .context("无法创建配置，已有文件不会被覆盖")?;
        if is_json {
            f.write_all(b"{\"apps\":[]}\n")?;
        } else {
            f.write_all(include_bytes!("../slyne.example.toml"))?;
        }
        println!("已创建 {}。请配置节点和应用。", args.config.display());
        return Ok(());
    }
    let raw = std::fs::read_to_string(&args.config).context("未读取到配置，请先运行 slyne init")?;
    let s: Settings = if is_json {
        serde_json::from_str(&raw).ok()
    } else {
        toml::from_str(&raw).ok()
    }
    .context("无法解析配置，请检查键名、引号和数组。旧版全机规则需要迁移为 apps")?;
    if let Cmd::Nodes { import } = args.cmd {
        let mut metadata = subscription::Subscription::default();
        let (nodes, skipped) = nodes::load_with_metadata(
            s.providers.first().context("尚未添加代理商")?,
            &mut metadata,
        )?;
        let mut report = json!({"schema":2,"ok":true,"nodes":nodes.len(),"skipped":skipped});
        if import {
            report["metadata"] = json!(metadata);
            report["labels"] = json!(nodes.iter().map(|n| &n["name"]).collect::<Vec<_>>());
            report["catalog"] = json!(vault::seal(&nodes)?);
        }
        println!("{report}");
        return Ok(());
    }
    let plan = Plan::compile(&s)?;
    let addr = |port| SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
    let reachable =
        |p| TcpStream::connect_timeout(&addr(p).into(), Duration::from_millis(250)).is_ok();
    let ports: Vec<_> = plan.0.iter().map(|r| r.port).collect();
    let count: usize = plan.0.iter().map(|r| r.apps.len()).sum();
    let session: Option<PathBuf> = None;
    #[cfg(windows)]
    let session = match &args.cmd {
        Cmd::Run {
            desktop_session: Some(channel),
            ..
        } => Some(channel.root()?),
        _ => session,
    };
    let meter = matches!(&args.cmd, Cmd::Run { traffic: true, .. });
    let (local, check, json, stdio) = match args.cmd {
        Cmd::Plan => {
            println!(
                "{}",
                json!({"schema":2,"ok":true,"listeners":plan.0.iter().map(|r|
                json!({"port":r.port,"apps":r.apps})).collect::<Vec<_>>()})
            );
            return Ok(());
        }
        Cmd::Status { json } => {
            let up = ports.iter().copied().all(reachable);
            if json {
                println!(
                    "{}",
                    json!({"schema":2,"ok":true,"ports":ports,"apps":count,
                    "listener_reachable":up,"listener_identity_verified":false})
                );
            } else {
                println!(
                    "本地端口 {ports:?} · {}（仅检查端口，不验证进程身份）",
                    if up { "可连接" } else { "未就绪" }
                );
            }
            return Ok(());
        }
        Cmd::Exec { command } => {
            let port = plan.port_for(&command[0])?;
            ensure!(reachable(port), "请先启动 Slyne");
            let proxy = format!("http://{}", addr(port));
            let mut child = Command::new(&command[0]);
            child.args(&command[1..]);
            runtime::strip_links(&mut child);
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
            std::process::exit(child.status().context("无法启动应用")?.code().unwrap_or(1));
        }
        Cmd::Check { local, json } => (local, true, json, false),
        Cmd::Run { local, stdio, .. } => (local, false, false, stdio),
        _ => unreachable!(),
    };
    run_config(
        &s,
        &plan,
        local,
        check,
        json,
        stdio,
        session.as_deref(),
        meter,
    )
}

fn run_config(
    s: &Settings,
    plan: &Plan,
    local: bool,
    check: bool,
    json: bool,
    stdio: bool,
    session: Option<&Path>,
    meter: bool,
) -> Result<()> {
    let local = local || !plan.requires_filter();
    ensure!(
        check || local || cfg!(windows),
        "自动接管仅支持 Windows，请使用 --local"
    );
    let desktop_port = session.map(|_| plan.desktop_port()).transpose()?;
    let (mut yaml, len, skipped) = plan.mihomo(s, local, desktop_port, meter)?;
    let ports: Vec<_> = plan.0.iter().map(|r| r.port).collect();
    let count: usize = plan.0.iter().map(|r| r.apps.len()).sum();
    let meter = if meter {
        let mut taken = ports.clone();
        taken.extend(desktop_port);
        Some(traffic::Meter::configure(&mut yaml, &taken)?)
    } else {
        None
    };
    let dir = tempfile::Builder::new().prefix("slyne-").tempdir()?;
    let cfg = dir.path().join("slyne.yaml");
    std::fs::write(&cfg, yaml)?;
    let mut core = runtime::command(&s.core);
    core.arg("-d").arg(dir.path()).arg("-f").arg(&cfg);
    let status = runtime::command(&s.core)
        .arg("-t")
        .arg("-d")
        .arg(dir.path())
        .arg("-f")
        .arg(&cfg)
        .status()
        .context("无法运行 Mihomo，请检查内核路径")?;
    ensure!(
        status.success(),
        "Mihomo 拒绝此配置，请检查内核版本和所选节点协议"
    );
    let report = json!({"schema":2,"ok":true,"desktop_port":desktop_port,"nodes":len,"skipped":skipped,"apps":count,
        "mode":if local{"local"}else{"apps"},"ports":ports,"listeners":plan.0.iter().map(|r|json!({"port":r.port,"apps":r.apps,"saved_targets":r.saved_targets,
            "include_children":r.include_children,"wsl_host":!local && r.wsl_scope.is_some()})).collect::<Vec<_>>()});
    if check {
        if json {
            println!("{report}");
        } else {
            println!("配置通过 · {count} 个应用 · {len} 个节点 · 跳过 {skipped} 项");
        }
        return Ok(());
    }
    runtime::run(
        s,
        plan,
        core,
        dir.path(),
        local,
        stdio,
        report,
        session,
        meter,
    )
}
