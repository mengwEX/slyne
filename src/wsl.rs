use anyhow::{Context, Result, ensure};
use std::{
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, ExitStatus},
};

pub fn command() -> Result<Command> {
    let root = std::env::var_os("SystemRoot").context("找不到 Windows 系统目录")?;
    Ok(Command::new(
        PathBuf::from(root).join("System32").join("wsl.exe"),
    ))
}

fn output_text(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.chunks_exact(2).take(16).any(|b| b[1] == 0) {
        let chars: Vec<_> = bytes
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        return String::from_utf16_lossy(&chars)
            .trim_start_matches('\u{feff}')
            .to_owned();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

pub fn distros() -> Result<Vec<String>> {
    let result = command()?
        .args(["--list", "--quiet"])
        .creation_flags(0x08000000)
        .output()
        .context("无法列出 WSL 发行版")?;
    ensure!(result.status.success(), "Windows 没有返回可用的 WSL 发行版");
    Ok(output_text(&result.stdout)
        .lines()
        .map(str::trim)
        .filter(|name| !name.is_empty() && !name.chars().any(char::is_control))
        .map(str::to_owned)
        .collect())
}

#[allow(dead_code)]
pub fn exec(distro: &str, port: u16, args: &[String]) -> Result<ExitStatus> {
    ensure!(
        distros()?
            .iter()
            .any(|name| name.eq_ignore_ascii_case(distro)),
        "未找到配置的 WSL 发行版"
    );
    let addr = format!("http://127.0.0.1:{port}");
    let mut launch = command()?;
    launch.args(["--distribution", distro, "--exec", "env", "--"]);
    for key in [
        "http_proxy",
        "https_proxy",
        "all_proxy",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
    ] {
        launch.arg(format!("{key}={addr}"));
    }
    launch.args([
        "no_proxy=localhost,127.0.0.1,::1",
        "NO_PROXY=localhost,127.0.0.1,::1",
    ]);
    launch.args(args);
    launch.status().context("无法在 WSL 启动命令")
}
