//! User-requested measurements run in a separate Mihomo process without
//! opening a proxy listener or touching an active application's routing.
use crate::{profile::Provider, runtime, traffic::Meter};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{
    io::Write,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Target {
    Openai,
    Github,
}

pub fn measure(
    core: &Path,
    p: &Provider,
    only: Option<usize>,
    target: Target,
    stdio: bool,
) -> Result<()> {
    let url = match target {
        Target::Openai => "https://openai.com/robots.txt",
        Target::Github => "https://github.com/robots.txt",
    };
    let settings = serde_json::from_value(p.config(0))?;
    let (nodes, _) = crate::nodes::load_nodes(&settings)?;
    ensure!(
        only.is_none_or(|v| v > 0 && v <= nodes.len()),
        "节点序号超出范围"
    );
    let mut proxies = vec![];
    let mut indices = vec![];
    for (n, mut node) in nodes.into_iter().enumerate() {
        let index = n + 1;
        if only.is_some_and(|i| index != i) {
            continue;
        }
        node["name"] = serde_yaml_ng::Value::from(format!("route-{index}"));
        indices.push(index);
        proxies.push(node);
    }
    ensure!(!indices.is_empty(), "没有可用节点");
    let mut yaml = serde_yaml_ng::to_string(
        &json!({"proxies":proxies,"allow-lan":false,"log-level":"silent","rules":["MATCH,REJECT"],"find-process-mode":"off","geo-auto-update":false}),
    )?;
    let controller = Meter::configure(&mut yaml, &[])?;
    let dir = tempfile::Builder::new()
        .prefix("slyne-latency-")
        .tempdir()?;
    let file = dir.path().join("mihomo.yaml");
    std::fs::write(&file, &yaml)?;
    let mut worker = runtime::Worker::start(
        runtime::command(core)
            .arg("-d")
            .arg(dir.path())
            .arg("-f")
            .arg(&file),
    )
    .context("无法打开 Mihomo，请在设置中准备内核")?;
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(7))
        .build()?;
    let start = Instant::now();
    while !controller
        .get(&client, "version")
        .send()
        .is_ok_and(|r| r.status().is_success())
    {
        worker
            .alive()
            .context("测速内核启动失败，节点配置可能不兼容")?;
        ensure!(start.elapsed() < Duration::from_secs(6), "等待测速内核超时");
        thread::sleep(Duration::from_millis(60));
    }
    let cancel = Arc::new(AtomicBool::new(false));
    if stdio {
        let token = cancel.clone();
        thread::spawn(move || {
            let _ = std::io::stdin().read_line(&mut String::new());
            token.store(true, Ordering::Relaxed);
        });
    }
    let cursor = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..indices.len().min(6) {
            scope.spawn(|| {
                while !cancel.load(Ordering::Relaxed) {
                    let Some(&index) = indices.get(cursor.fetch_add(1, Ordering::Relaxed)) else {
                        break;
                    };
                    let ms = controller
                        .get(&client, &format!("proxies/route-{index}/delay"))
                        .query(&[("url", url), ("timeout", "5000"), ("expected", "200")])
                        .send()
                        .and_then(|r| r.error_for_status())
                        .ok()
                        .and_then(|r| serde_json::from_reader::<_, serde_json::Value>(r).ok())
                        .and_then(|r| r["delay"].as_u64());
                    let result = json!({"ok":true,"schema":1,"index":index,"delay_ms":ms});
                    if writeln!(std::io::stdout(), "{result}").is_err() {
                        cancel.store(true, Ordering::Relaxed);
                    }
                }
            });
        }
    });
    worker.alive()
}
