use anyhow::{Context, Result, ensure};
use std::{
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, ExitStatus},
};

// A WSL VM has one Windows socket owner. Different distributions cannot
// be selected by rules on the host, so never silently widen an old rule.
#[allow(dead_code)]
pub fn host_mode(scope: &str) -> Result<String> {
    let distros = distros()?;
    ensure!(!distros.is_empty(), "没有可用的 WSL 发行版");
    if scope != "*" {
        ensure!(
            distros.len() == 1 && distros[0].eq_ignore_ascii_case(scope),
            "旧配置只选择了一个发行版。Windows 只能接管整台 WSL 虚拟机，请重新选择 WSL 或停用这条旧配置。"
        );
    }
    let mut query = command()?;
    if scope != "*" {
        query.args(["--distribution", scope]);
    }
    let info = query
        .args(["--exec", "/usr/bin/wslinfo", "--networking-mode"])
        .creation_flags(0x08000000)
        .output()
        .context("无法读取 WSL 网络模式")?;
    ensure!(
        info.status.success(),
        "无法识别当前 WSL 网络模式。请使用支持 wslinfo 的 WSL 2。"
    );
    let mode = output_text(&info.stdout).trim().to_ascii_lowercase();
    ensure!(
        matches!(
            mode.as_str(),
            "consomme" | "virtioproxy" | "mirrored" | "nat" | "bridged" | "none"
        ),
        "无法识别当前 WSL 网络模式"
    );
    Ok(mode)
}

pub fn launcher(path: &str) -> bool {
    let file = path.rsplit(['/', '\\']).next().unwrap_or_default();
    [
        "wsl.exe",
        "wslhost.exe",
        "wslservice.exe",
        "vmmemwsl.exe",
        "wslrelay.exe",
        "wslg.exe",
        "wslsettings.exe",
    ]
    .iter()
    .any(|name| file.eq_ignore_ascii_case(name))
}

// Desktop discovery must not start the WSL VM or trigger installation prompts.
pub fn registered() -> Vec<String> {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Registry::*;
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }
    fn string(key: HKEY, subkey: &str, name: &str) -> Option<String> {
        let mut buf = [0u16; 512];
        let mut bytes = (buf.len() * 2) as u32;
        let result = unsafe {
            RegGetValueW(
                key,
                wide(subkey).as_ptr(),
                wide(name).as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                buf.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if result != 0 || bytes < 4 {
            return None;
        }
        String::from_utf16(&buf[..bytes as usize / 2 - 1]).ok()
    }
    let mut root = null_mut();
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Lxss");
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, KEY_READ, &mut root) } != 0 {
        return vec![];
    }
    let default = string(root, "", "DefaultDistribution");
    let mut names = Vec::new();
    for i in 0..1024 {
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        if unsafe {
            RegEnumKeyExW(
                root,
                i,
                buf.as_mut_ptr(),
                &mut len,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        } != 0
        {
            break;
        }
        let id = String::from_utf16_lossy(&buf[..len as usize]);
        if !id.starts_with('{') {
            continue;
        }
        if let Some(name) = string(root, &id, "DistributionName")
            .filter(|name| valid_name(name) && !name.starts_with("docker-desktop"))
        {
            names.push((
                !default
                    .as_ref()
                    .is_some_and(|d| d.eq_ignore_ascii_case(&id)),
                name,
            ));
        }
    }
    unsafe {
        RegCloseKey(root);
    }
    names.sort();
    names.into_iter().map(|(_, name)| name).collect()
}

pub fn valid_name(distro: &str) -> bool {
    !distro.is_empty()
        && distro.len() <= 128
        && distro.trim() == distro
        && !distro.starts_with('-')
        && !distro.chars().any(char::is_control)
}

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
