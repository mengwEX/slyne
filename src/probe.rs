use anyhow::{Context, Result, ensure};
use std::{
    io::Read,
    time::{Duration, Instant},
};

const TARGET: &str = "https://api.openai.com/v1/models";

fn check_response(status: u16, body: &[u8]) -> Result<()> {
    if status != 401 {
        let denied = serde_json::from_slice::<serde_json::Value>(body)
            .is_ok_and(|v| v["error"]["code"] == "unsupported_country_region_territory");
        ensure!(
            !denied,
            "OpenAI 拒绝了当前访问地区（HTTP {status}）。请核对服务支持的地区和实际登录环境。"
        );
        ensure!(
            (200..300).contains(&status),
            "OpenAI 请求被拒绝或服务异常（HTTP {status}），未验证登录。"
        );
    }
    Ok(())
}

pub fn openai(port: u16) -> Result<(u16, u128)> {
    ensure!(port >= 1024, "代理端口无效");
    let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{port}"))?;
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .proxy(proxy)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .build()?;
    let start = Instant::now();
    let response = client
        .get(TARGET)
        .send()
        .context("指定的本地代理未能连通 OpenAI API")?;
    // The endpoint is queried without an API key. HTTP 401 confirms that TLS
    // and proxy CONNECT reached OpenAI, without sending any user credentials.
    let status = response.status().as_u16();
    if status != 401 {
        let mut body = Vec::new();
        response.take(8192).read_to_end(&mut body)?;
        check_response(status, &body)?;
    }
    Ok((status, start.elapsed().as_millis()))
}

/// Check the real guest path without reading shell startup files, curlrc or
/// proxy settings. The event only measures capture during this request.
pub fn wsl_https() -> Result<(u16, u128)> {
    use std::os::windows::{
        io::{FromRawHandle, OwnedHandle},
        process::CommandExt,
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0},
        System::Threading::{CreateEventW, WaitForSingleObject},
    };
    let name: Vec<_> = crate::wsl_owner::PROBE_EVENT
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // SAFETY: name is terminated, the handle is kept open until the request
    // ends, and there is just one owner of the handle returned here.
    let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, name.as_ptr()) };
    let existing = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    ensure!(!event.is_null(), "无法创建 WSL 连接检查通知");
    let _handle = unsafe { OwnedHandle::from_raw_handle(event) };
    ensure!(!existing, "另一项 WSL 连接检查正在进行");
    let start = Instant::now();
    let output = crate::wsl::command()?
        .args([
            "--exec",
            "/usr/bin/curl",
            "-q",
            "--noproxy",
            "*",
            "--silent",
            "--max-time",
            "12",
            "--max-filesize",
            "8192",
            "--write-out",
            "\n%{http_code}",
            TARGET,
        ])
        .creation_flags(0x08000000)
        .output()
        .context("无法从默认 WSL 发行版运行 curl")?;
    let captured = unsafe { WaitForSingleObject(event, 0) } == WAIT_OBJECT_0;
    let text = String::from_utf8_lossy(&output.stdout);
    let (body, code) = text
        .rsplit_once('\n')
        .context("无法执行 WSL 连接检查。默认发行版需要 /usr/bin/curl。")?;
    let status = code
        .trim()
        .parse::<u16>()
        .context("无法读取 WSL 的 HTTPS 状态")?;
    if !captured {
        if status == 0 {
            anyhow::bail!(
                "未观察到 WSL 的 TCP 443 转发，也未收到 HTTPS 响应。请检查网络模式、过滤器和 DNS。"
            );
        }
        let reason = check_response(status, body.as_bytes())
            .err()
            .map_or_else(|| format!("API 返回 HTTP {status}。"), |e| e.to_string());
        anyhow::bail!("未观察到 WSL 的 TCP 443 转发。{reason}");
    }
    ensure!(
        status != 0 && output.status.success(),
        "已捕获 WSL 连接，HTTPS 请求未完成。请检查所选节点和网络。"
    );
    check_response(status, body.as_bytes())
        .map_err(|err| anyhow::anyhow!("已捕获 WSL 连接。{err}"))?;
    Ok((status, start.elapsed().as_millis()))
}
