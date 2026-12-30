use anyhow::{Context, Result, ensure};
use std::time::{Duration, Instant};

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
        .get("https://api.openai.com/v1/models")
        .send()
        .context("指定的本地代理未能连通 OpenAI API")?;
    // The endpoint is queried without an API key. HTTP 401 confirms that TLS
    // and proxy CONNECT reached OpenAI, without sending any user credentials.
    Ok((response.status().as_u16(), start.elapsed().as_millis()))
}
