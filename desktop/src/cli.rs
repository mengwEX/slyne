//! The window talks only to the installed Slyne companion, never to the network.
use serde::Deserialize;
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

#[derive(Debug, Clone, Deserialize)]
pub struct Application {
    pub name: String,
    pub path: String,
    pub selected: bool,
    pub running: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Source {
    pub id: String,
    pub label: String,
    pub nodes: Vec<Node>,
    pub allowance: Option<crate::allowance::Plan>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Node {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct NodeSelection {
    pub source_id: String,
    pub node_id: String,
    pub state: String,
}

#[derive(Debug, Deserialize)]
pub struct LocalListener {
    pub scope: String,
    pub state: String,
    pub running: bool,
    pub app_capture: bool,
    pub tun: bool,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub session: Option<String>,
    pub browser_profile: Option<String>,
    pub browser_revision: Option<String>,
}
impl LocalListener {
    pub fn known(&self) -> bool {
        self.scope == "managed_loopback" && !self.app_capture && !self.tun
    }
    pub fn on(&self) -> bool {
        self.known()
            && self.state == "running"
            && self.running
            && self.host.as_deref() == Some("127.0.0.1")
            && self.port.is_some_and(|p| p > 0)
            && self
                .session
                .as_deref()
                .is_some_and(|s| s.len() == 32 && s.bytes().all(|v| v.is_ascii_hexdigit()))
    }
}
#[derive(Default, Debug, Deserialize)]
pub struct Reply {
    pub local_listener: Option<LocalListener>,
    #[serde(flatten)]
    pub updater_wire: crate::updates_panel::Wire,
    #[serde(flatten)]
    pub browser_wire: crate::ui::browser_rules::Wire,
    pub ok: bool,
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub mode: String,
    pub apps: Option<Vec<Application>>,
    pub running_inventory: Option<String>,
    #[serde(default)]
    pub subscription_configured: bool,
    pub sources: Option<Vec<Source>>,
    pub source_capabilities: Option<crate::ui::provider_flow::Caps>,
    pub refreshed_source_id: Option<String>,
    pub address_stored: Option<bool>,
    pub selection: Option<NodeSelection>,
    pub schema: Option<u8>,
    pub scope: Option<String>,
    pub state: Option<crate::telemetry::State>,
    #[serde(default)]
    pub live: bool,
    pub rate: Option<crate::telemetry::Rate>,
    pub connection_count: Option<usize>,
    #[serde(default)]
    pub connections: Vec<crate::telemetry::Connection>,
    #[serde(default)]
    pub events: Vec<crate::telemetry::EngineEvent>,
}

impl Reply {
    pub fn saved_app_intent(&self) -> bool {
        self.ok && self.schema == Some(1) && self.scope.is_none()
            && self.browser_wire.applied_live == Some(false)
    }

    pub fn active(&self) -> bool {
        self.ok && self.running && self.mode == "app-routing"
    }
}

#[derive(Clone)]
pub struct Cli {
    binary: PathBuf,
    config: Option<PathBuf>,
}

pub struct Call {
    pub verb: &'static str,
    pub args: Vec<String>,
    pub body: Option<Zeroizing<Vec<u8>>>,
}
impl Call {
    pub fn plain(verb: &'static str) -> Self {
        Self {
            verb,
            body: None,
            args: vec![],
        }
    }
    pub fn option(mut self, key: &'static str, value: &str) -> Self {
        self.args.extend([key.into(), value.to_string()]);
        self
    }
    pub fn json(verb: &'static str, body: impl serde::Serialize) -> Result<Self, &'static str> {
        let body = serde_json::to_vec(&body).map_err(|_| "Could not encode the request.")?;
        Ok(Self {
            verb,
            args: vec![],
            body: Some(Zeroizing::new(body)),
        })
    }
}

const OUTPUT_LIMIT: u64 = 2 * 1024 * 1024;

impl Cli {
    pub fn adjacent(config: Option<PathBuf>) -> Result<Self, &'static str> {
        let exe = std::env::current_exe().map_err(|_| "Could not locate the installed app.")?;
        let name = if cfg!(windows) {
            "relay-rs.exe"
        } else {
            "relay-rs"
        };
        let binary = exe.with_file_name(name);
        if !binary.is_file() {
            return Err("The Slyne command-line companion is missing. Reinstall Slyne.");
        }
        Ok(Self { binary, config })
    }

    pub fn call(&self, call: Call) -> Result<Reply, &'static str> {
        // Download checks the manifest again (10s), streams the package (120s)
        // and verifies the database. This call is already dispatched off the UI thread.
        let secs=if call.verb=="update-download" {155} else {25};
        self.call_with_timeout(call, Duration::from_secs(secs))
    }

    fn call_with_timeout(&self, call: Call, timeout: Duration) -> Result<Reply, &'static str> {
        let (reply, succeeded): (Reply, bool) = self.exchange(call, timeout)?;
        if !succeeded && reply.ok {
            return Err("The Slyne companion exited unexpectedly.");
        }
        Ok(reply)
    }

    pub fn live_call(&self, call: Call) -> Result<crate::live_selection::Wire, &'static str> {
        let (reply, succeeded): (crate::live_selection::Wire, bool) =
            self.exchange(call, Duration::from_secs(7))?;
        if !succeeded && reply.ok {
            return Err("The Slyne companion exited unexpectedly.");
        }
        Ok(reply)
    }

    fn exchange<T: serde::de::DeserializeOwned>(&self, call: Call, timeout: Duration)
        -> Result<(T, bool), &'static str> {
        if !self.binary.is_file() {
            return Err("The Slyne command-line companion is missing. Reinstall Slyne.");
        }
        let mut command = Command::new(&self.binary);
        if let Some(path) = &self.config {
            command.arg("--config").arg(absolute_config(path)?);
        }
        command
            .args(["desktop", call.verb])
            .args(&call.args)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(if call.body.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            });

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            command.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = command
            .spawn()
            .map_err(|_| "Could not launch the Slyne companion.")?;
        // Both pipes are serviced while the deadline is running. No terminal or argument
        // contains the subscription, and stdout/stderr are never shown or logged.
        let out = child.stdout.take().expect("piped stdout");
        let reader = thread::spawn(move || {
            let mut data = Zeroizing::new(Vec::new());
            out.take(OUTPUT_LIMIT + 1).read_to_end(&mut data)?;
            Ok::<_, std::io::Error>(data)
        });
        let writer = call.body.map(|body| {
            let mut input = child.stdin.take().expect("piped stdin");
            thread::spawn(move || input.write_all(&body))
        });
        let deadline = Instant::now() + timeout;
        let mut exit = None;
        loop {
            if exit.is_none() {
                match child.try_wait() {
                    Ok(status) => exit = status,
                    Err(_) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err("Could not read the Slyne companion's exit status.");
                    }
                }
            }
            if exit.is_some()
                && reader.is_finished()
                && writer.as_ref().is_none_or(|w| w.is_finished())
            {
                break;
            }
            if Instant::now() >= deadline {
                if exit.is_none() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                return Err("The Slyne companion did not respond in time.");
            }
            thread::sleep(Duration::from_millis(15));
        }
        if let Some(writer) = writer {
            writer
                .join()
                .map_err(|_| "Could not write to the Slyne companion.")?
                .map_err(|_| "Could not write to the Slyne companion.")?;
        }
        let bytes = reader
            .join()
            .map_err(|_| "Could not read the Slyne companion response.")?
            .map_err(|_| "Could not read the Slyne companion response.")?;
        if bytes.len() as u64 > OUTPUT_LIMIT {
            return Err("The Slyne companion returned too much data.");
        }
        let reply = serde_json::from_slice(&bytes)
            .map_err(|_| "Invalid response from the Slyne companion. Update both together.")?;
        Ok((reply, exit.is_some_and(|status| status.success())))
    }
}

fn absolute_config(path: &Path) -> Result<PathBuf, &'static str> {
    if path.is_absolute() {
        return Ok(path.to_owned());
    }
    std::env::current_dir()
        .map(|cwd| cwd.join(path))
        .map_err(|_| "Could not locate the Slyne configuration.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routing_needs_positive_verified_mode() {
        for json in [
            r#"{"ok":false,"running":true,"mode":"app-routing"}"#,
            r#"{"ok":true,"running":true,"mode":"unavailable"}"#,
            r#"{"ok":true,"running":false,"mode":"app-routing"}"#,
        ] {
            assert!(!serde_json::from_str::<Reply>(json).unwrap().active());
        }
        assert!(
            serde_json::from_str::<Reply>(r#"{"ok":true,"running":true,"mode":"app-routing"}"#)
                .unwrap()
                .active()
        );
    }

    #[test]
    fn sources_share_a_node_label_without_sharing_selection_identity() {
        let reply: Reply = serde_json::from_str(
            r#"{
            "ok":true,"applied_live":false,"sources":[
              {"id":"work","label":"Work","nodes":[{"id":"abc","label":"Central"}]},
              {"id":"personal","label":"Personal","nodes":[{"id":"abc","label":"Central"}]}
            ],"selection":{"source_id":"personal","node_id":"abc","state":"available"}
        }"#,
        )
        .unwrap();
        assert!(!reply.active());
        let sources = reply.sources.unwrap();
        assert_eq!(sources[0].nodes[0].label, sources[1].nodes[0].label);
        let saved = reply.selection.unwrap();
        assert_eq!(saved.source_id, sources[1].id);
        assert_ne!(saved.source_id, sources[0].id);
    }

    #[cfg(unix)]
    #[test]
    fn companion_uses_json_stdin_and_reports_verified_state() {
        use std::os::unix::fs::PermissionsExt as _;
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "relay-desktop-cli-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        struct TestDir(PathBuf);
        impl Drop for TestDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = TestDir(dir);
        let cli = Cli {
            binary: dir.0.join("relay-rs"),
            config: None,
        };
        std::fs::write(
            &cli.binary,
            r#"#!/bin/sh
[ "$#" = 2 ] && [ "$1" = desktop ] || exit 1
if [ "$2" = import ]; then
    read -r body || [ -n "$body" ] || exit 1
    [ "$body" = '{"source":"https://example.test/secret-fixture"}' ] || exit 1
    printf '{"ok":true}\n'
elif [ "$2" = status ]; then
    printf '{"ok":true,"running":true,"mode":"app-routing"}\n'
else
    exit 1
fi
"#,
        )
        .unwrap();
        std::fs::set_permissions(&cli.binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        let imported = cli
            .call(
                Call::json(
                    "import",
                    serde_json::json!({
                        "source": "https://example.test/secret-fixture"
                    }),
                )
                .unwrap(),
            )
            .unwrap();
        assert!(imported.ok && !imported.active());
        assert!(cli.call(Call::plain("status")).unwrap().active());
    }
}
