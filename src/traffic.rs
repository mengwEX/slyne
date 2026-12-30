//! Session-scoped telemetry. Only aggregate counters leave this process.
use anyhow::{Context, Result};
use std::{
    io::{self, BufRead, BufReader, Write},
    net::TcpListener,
    time::Duration,
};

#[derive(Clone)]
pub struct Meter {
    addr: std::net::SocketAddr,
    secret: String,
}

impl Meter {
    pub fn configure(yaml: &mut String, occupied: &[u16]) -> Result<Self> {
        let addr = loop {
            let socket = TcpListener::bind(("127.0.0.1", 0))?;
            let addr = socket.local_addr()?;
            if !occupied.contains(&addr.port()) {
                break addr;
            }
        };
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes)
            .ok()
            .context("无法创建流量统计会话")?;
        let secret: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        yaml.push_str(&format!(
            "\nexternal-controller: '{addr}'\nsecret: '{secret}'\n"
        ));
        Ok(Self { addr, secret })
    }

    pub fn get(
        &self,
        client: &reqwest::blocking::Client,
        path: &str,
    ) -> reqwest::blocking::RequestBuilder {
        client
            .get(format!("http://{}/{}", self.addr, path))
            .bearer_auth(&self.secret)
    }
    pub fn switch(&self, changes: &[(usize, usize, usize)]) -> bool {
        let Ok(client) = reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(2))
            .build()
        else {
            return false;
        };
        changes.iter().all(|(slot, provider, node)| {
            let body = serde_json::json!({"name":format!("provider-{provider}-{node}")});
            client
                .put(format!("http://{}/proxies/route-{slot}", self.addr))
                .bearer_auth(&self.secret)
                .header("content-type", "application/json")
                .body(body.to_string())
                .send()
                .is_ok_and(|res| res.status().is_success())
        })
    }
    pub fn start(self) {
        std::thread::spawn(move || {
            let Ok(client) = reqwest::blocking::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(2))
                .timeout(None)
                .build()
            else {
                return;
            };
            loop {
                let result = self
                    .get(&client, "traffic")
                    .send()
                    .and_then(|r| r.error_for_status());
                if let Ok(response) = result {
                    let mut prev = None;
                    for line in BufReader::new(response).lines() {
                        let Ok(line) = line else {
                            break;
                        };
                        if line.len() > 1024 {
                            break;
                        }
                        let Ok(data) = serde_json::from_str::<serde_json::Value>(&line) else {
                            continue;
                        };
                        let (Some(up), Some(down), Some(sent), Some(received)) = (
                            data["up"].as_u64(),
                            data["down"].as_u64(),
                            data["upTotal"].as_u64(),
                            data["downTotal"].as_u64(),
                        ) else {
                            continue;
                        };
                        let sample = (up, down, sent, received);
                        if prev == Some(sample) {
                            continue;
                        }
                        prev = Some(sample);
                        let event = serde_json::json!({"traffic":{"up":up,"down":down,"sent":sent,"received":received}});
                        if writeln!(io::stdout(), "{event}").is_err() {
                            return;
                        }
                    }
                }
                if writeln!(io::stdout(), "{{\"traffic\":null}}").is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_secs(3));
            }
        });
    }
}
