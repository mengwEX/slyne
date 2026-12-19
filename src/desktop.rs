use crate::config::{self, Settings};
use anyhow::{Context, Result, ensure};
use clap::Subcommand;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const MAX_INPUT: u64 = 16 * 1024;

#[derive(Subcommand)]
pub enum Action {
    Status,
    /// Manage only traffic explicitly sent to a local listener. Never starts application capture.
    ListenerStart {
        #[arg(long)]
        browser_profile: Option<String>,
        #[arg(long, requires = "browser_profile")]
        if_profile_revision: Option<String>,
    },
    ListenerStatus,
    /// Stop only the managed session. A supplied session protects against stale clicks.
    ListenerStop {
        #[arg(long)]
        if_session: Option<String>,
    },
    /// Explicit second loopback session: use the selected proxy or reject. Never captures apps.
    ProxyIngressStart {
        #[arg(long)]
        port: u16,
    },
    /// Read the separately owned proxy-only ingress, not the general or browser listener.
    ProxyIngressStatus,
    /// Stop only the specified proxy-only ingress session.
    ProxyIngressStop {
        #[arg(long)]
        if_session: String,
    },
    #[command(hide = true)]
    ListenerHost {
        session: String,
        #[arg(long)]
        browser_profile: Option<String>,
        #[arg(long, requires = "browser_profile")]
        if_profile_revision: Option<String>,
        #[arg(long, conflicts_with = "browser_profile")]
        proxy_ingress_port: Option<u16>,
    },
    Start,
    /// Check explicitly configured signed preview update metadata; never install.
    UpdateCheck,
    /// Stage a verified installer selected by the user. Reads {"path":"..."} from stdin.
    UpdateStage,
    /// Download this exact update offer over trusted HTTPS. Reads {"offer":"..."} from stdin; never installs.
    UpdateDownload,
    Stop,
    Apps,
    /// Change app selection. Reads {"path":"...","enabled":true} from stdin.
    Select,
    /// Import a subscription. Reads {"source":"..."} from stdin.
    Import,
    Sources,
    /// Add/refresh one source from a local file or HTTPS URL on stdin; never save the URL.
    SourceImport,
    /// Refresh a previously saved source. stdin: {source_id,source:<HTTPS URL>}.
    SourceRefresh,
    /// Choose an exit. stdin: {source_id,node_id}.
    NodeSelect,
    /// Inspect a Relay-owned live selector. Does not save or apply a node.
    NodeStatus,
    /// Switch only the opted-in running session. JSON body: if_session, if_current, target.
    NodeApply,
    /// Import an optional local provider metadata export. stdin: {source_id,metadata_file}.
    SourceAllowance,
    /// Inspect saved browser-only policies. Does not read active browser settings.
    BrowserProfiles,
    /// Create or replace one policy at its known revision. JSON on stdin.
    BrowserProfileSave,
    /// Remove one policy at its known revision. Does not change browser settings.
    BrowserProfileDelete,
    /// Explain a hypothetical one-host decision for a saved policy (not live).
    BrowserProfileTrace,
    /// Generate an inline PAC for an exact verified local browser session. Does not configure a browser.
    BrowserProfileHandoff,
    Diagnostics,
    DiagnosticLogs,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    path: String,
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Installer {
    path: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Download { offer: String }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Subscription {
    source: String,
}

pub fn execute(action: Action, path: Option<PathBuf>) -> i32 {
    let outcome = (|| run(action, &path.map_or_else(default_path, Ok)?))();
    let (output, rc) = match outcome {
        Ok(output) => (output, 0),
        Err(err) => (json!({"schema":1, "ok":false, "error":err.to_string()}), 1),
    };
    println!("{output}");
    rc
}

fn default_path() -> Result<PathBuf> {
    let root = if cfg!(windows) {
        env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|p| {
                let bundled_preview = env::current_exe().ok()
                    .and_then(|p| p.parent().and_then(Path::file_name).map(|name| name.to_owned()))
                    .is_some_and(|name| name == "Relay RS Preview");
                p.join(if bundled_preview { "RelayRSPreview" } else { "RelayRS" })
            })
    } else if cfg!(target_os = "macos") {
        env::var_os("HOME")
            .map(PathBuf::from)
            .map(|p| p.join("Library/Application Support/RelayRS"))
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|p| p.join(".config"))
            })
            .map(|p| p.join("relay-rs"))
    };
    Ok(root.context("无法定位用户设置目录")?.join("relay.toml"))
}

fn read_input<T: serde::de::DeserializeOwned>() -> Result<T> {
    read_input_limit(MAX_INPUT)
}
fn read_input_limit<T: serde::de::DeserializeOwned>(limit: u64) -> Result<T> {
    let mut data = Vec::new();
    std::io::stdin()
        .lock()
        .take(limit + 1)
        .read_to_end(&mut data)
        .map_err(|_| anyhow::anyhow!("无法读取命令输入"))?;
    ensure!(data.len() as u64 <= limit, "命令输入太长");
    serde_json::from_slice(&data).map_err(|_| anyhow::anyhow!("命令输入不是有效的 JSON"))
}

pub(crate) fn read_settings(path: &Path) -> Result<toml::Table> {
    match fs::read_to_string(path) {
        Ok(s) => s.parse().map_err(|_| anyhow::anyhow!("配置无法解析")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(toml::Table::new()),
        Err(_) => anyhow::bail!("无法读取配置"),
    }
}

fn parent_of(file: &Path) -> &Path {
    file.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

pub(crate) fn lock_settings(path: &Path) -> Result<fs::File> {
    let parent = parent_of(path);
    fs::create_dir_all(parent).map_err(|_| anyhow::anyhow!("无法创建配置目录"))?;
    let mut name = path.file_name().context("无效配置路径")?.to_os_string();
    name.push(".lock");
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(parent.join(name))
        .map_err(|_| anyhow::anyhow!("无法打开配置锁"))?;
    lock.lock().map_err(|_| anyhow::anyhow!("无法锁定配置"))?;
    Ok(lock)
}

fn save_settings(path: &Path, table: toml::Table) -> Result<()> {
    let data = toml::to_string_pretty(&table).map_err(|_| anyhow::anyhow!("无法生成配置"))?;
    write_private(path, data.as_bytes())
}

pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = parent_of(path);
    fs::create_dir_all(parent).map_err(|_| anyhow::anyhow!("无法创建配置目录"))?;
    let mut f =
        tempfile::NamedTempFile::new_in(parent).map_err(|_| anyhow::anyhow!("无法创建临时配置"))?;
    f.write_all(bytes)
        .and_then(|_| f.as_file().sync_all())
        .map_err(|_| anyhow::anyhow!("无法保存配置"))?;
    f.persist(path)
        .map_err(|_| anyhow::anyhow!("无法替换配置"))?;
    Ok(())
}

fn status(path: &Path) -> Result<Value> {
    let settings = read_settings(path)?;
    Ok(
        json!({"schema":1,"ok":true,"running":false,"mode":"unavailable",
        "local_listener":crate::managed_listener::snapshot(path),
        "subscription_configured": crate::sources::configured(path)? || settings.contains_key("subscription_file")
            || settings.get("manual").and_then(toml::Value::as_array).is_some_and(|a| !a.is_empty())}),
    )
}

fn run(action: Action, path: &Path) -> Result<Value> {
    match action {
        Action::UpdateCheck => crate::update::execute(path, None),
        Action::UpdateDownload => {
            let input: Download = read_input()?;
            crate::update::execute_download(path, &input.offer)
        }
        Action::UpdateStage => {
            let input: Installer = read_input()?;
            crate::update::execute(path, Some(&input.path))
        }
        Action::Status | Action::Stop => status(path),
        Action::ListenerStatus => Ok(crate::managed_listener::status(path)),
        Action::ProxyIngressStart { port } => crate::managed_listener::ingress_start(&std::path::absolute(path)?, port),
        Action::ProxyIngressStatus => Ok(crate::managed_listener::ingress_status(path)),
        Action::ProxyIngressStop { if_session } => crate::managed_listener::ingress_stop(
            &std::path::absolute(path)?, &if_session,
        ),
        Action::ListenerStart {
            browser_profile,
            if_profile_revision,
        } => crate::managed_listener::start(
            &std::path::absolute(path)?,
            browser_profile,
            if_profile_revision,
        ),
        Action::ListenerStop { if_session } => {
            crate::managed_listener::stop(&std::path::absolute(path)?, if_session.as_deref())
        }
        Action::ListenerHost {
            session,
            browser_profile,
            if_profile_revision,
            proxy_ingress_port,
        } => crate::managed_listener::serve(path, session, browser_profile, if_profile_revision, proxy_ingress_port),
        Action::Start => anyhow::bail!("按应用分流后端未就绪，没有改动系统网络"),
        Action::Apps => {
            let settings = read_settings(path)?;
            let selected = selection_list(&settings);
            let mut apps = BTreeMap::new();
            let inventory = running_apps();
            let running_inventory = if inventory.is_ok() { "available" } else { "unavailable" };
            for p in inventory.unwrap_or_default() {
                apps.insert(path_key(&p), (p, true, false));
            }
            for p in selected {
                apps.entry(path_key(&p))
                    .and_modify(|a| a.2 = true)
                    .or_insert((p, false, true));
            }
            let apps: Vec<Value> = apps
                .into_values()
                .map(|(path, running, selected)| {
                    let name = Path::new(&path)
                        .file_name()
                        .and_then(|v| v.to_str())
                        .unwrap_or(&path);
                    json!({"path":path,"name":name,"running":running,"selected":selected})
                })
                .collect();
            Ok(json!({"schema":1,"ok":true,"apps":apps,"running_inventory":running_inventory}))
        }
        Action::Select => {
            let input: Selection = read_input()?;
            select(path, input)?;
            Ok(json!({"schema":1,"ok":true,"applied_live":false}))
        }
        Action::BrowserProfiles => crate::profile_ops::list(path),
        Action::BrowserProfileSave => crate::profile_ops::save(path, read_input_limit(256 * 1024)?),
        Action::BrowserProfileDelete => crate::profile_ops::delete(path, read_input()?),
        Action::BrowserProfileTrace => crate::profile_ops::trace(path, read_input()?),
        Action::BrowserProfileHandoff => {
            crate::profile_ops::handoff(&std::path::absolute(path)?, read_input()?)
        }
        Action::SourceAllowance => crate::sources::import_allowance(path, read_input()?),
        Action::Sources => crate::sources::list(path),
        Action::SourceImport => crate::sources::import(path, read_input()?),
        Action::SourceRefresh => crate::sources::refresh(path, read_input()?),
        Action::NodeSelect => crate::sources::select(path, read_input()?),
        Action::NodeStatus => Ok(crate::diagnostics::node_status(path)),
        Action::NodeApply => crate::diagnostics::apply_node(path, read_input()?),
        Action::Diagnostics => {
            let mut result = crate::diagnostics::sample(path, false);
            result["local_listener"] = crate::managed_listener::snapshot(path);
            Ok(result)
        }
        Action::DiagnosticLogs => Ok(crate::diagnostics::sample(path, true)),
        Action::Import => {
            let input: Subscription = read_input()?;
            import(path, &input.source)
        }
    }
}

fn path_key(p: &str) -> String {
    if cfg!(windows) {
        p.to_lowercase()
    } else {
        p.to_string()
    }
}

fn selection_list(settings: &toml::Table) -> Vec<String> {
    settings
        .get("selected_app_paths")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_str().map(str::to_string))
        .collect()
}

fn select(path: &Path, input: Selection) -> Result<()> {
    let original = Path::new(&input.path);
    ensure!(
        original.is_absolute()
            && input.path.len() <= 4096
            && !input.path.chars().any(char::is_control),
        "请选择完整的应用可执行文件路径"
    );
    let _lock = lock_settings(path)?;
    let mut settings = read_settings(path)?;
    let key = path_key(&input.path);
    let mut selected = selection_list(&settings);
    selected.retain(|p| path_key(p) != key);
    if input.enabled {
        ensure!(original.is_file(), "应用可执行文件不存在或不可访问");
        ensure!(selected.len() < 256, "已达到应用选择上限");
        selected.push(input.path);
    }
    selected.sort_by_key(|p| path_key(p));
    settings.insert(
        "selected_app_paths".into(),
        toml::Value::Array(selected.into_iter().map(toml::Value::String).collect()),
    );
    save_settings(path, settings)
}

fn import(path: &Path, source: &str) -> Result<Value> {
    let settings: Settings = toml::Value::Table(read_settings(path)?)
        .try_into()
        .map_err(|_| anyhow::anyhow!("配置字段无效"))?;
    let source = source.trim();
    ensure!(!source.is_empty(), "请提供订阅链接或本地文件");
    let bytes = if source.starts_with("https://") {
        config::download_subscription(source, settings.bootstrap_proxy.as_deref())?
    } else {
        let p = Path::new(source);
        ensure!(
            p.is_absolute() && p.is_file(),
            "请提供 HTTPS 链接或可读取的本地文件绝对路径"
        );
        config::read_bounded(fs::File::open(p).map_err(|_| anyhow::anyhow!("无法读取订阅文件"))?)?
    };
    let (nodes, skipped) = config::sanitize_nodes(config::parse_subscription(&bytes)?)?;
    // Keep credentials in a user-owned file; do not persist the source URL.
    let mut f = tempfile::Builder::new()
        .prefix("relay-subscription-")
        .suffix(".yaml")
        .tempfile_in({
            let p = parent_of(path);
            fs::create_dir_all(p).map_err(|_| anyhow::anyhow!("无法创建配置目录"))?;
            p
        })
        .map_err(|_| anyhow::anyhow!("无法准备订阅文件"))?;
    f.write_all(&bytes)
        .and_then(|_| f.as_file().sync_all())
        .map_err(|_| anyhow::anyhow!("无法保存订阅文件"))?;
    let saved = f
        .path()
        .canonicalize()
        .map_err(|_| anyhow::anyhow!("无法定位订阅文件"))?;
    let saved_text = saved.to_str().context("订阅文件路径无法编码")?.to_string();
    let _lock = lock_settings(path)?;
    let mut table = read_settings(path)?;
    // Keep the random destination path. Remove it if the settings transaction fails.
    let (_, kept) = f.keep().map_err(|_| anyhow::anyhow!("无法保留订阅文件"))?;
    let old = table.insert("subscription_file".into(), toml::Value::String(saved_text));
    if let Err(e) = save_settings(path, table) {
        let _ = fs::remove_file(&kept);
        return Err(e);
    }
    // Never unlink arbitrary source files from legacy or manually edited config.
    if let Some(old) = old.as_ref().and_then(toml::Value::as_str) {
        let candidate = Path::new(old);
        let own_file = candidate
            .file_name()
            .and_then(|p| p.to_str())
            .is_some_and(|n| n.starts_with("relay-subscription-") && n.ends_with(".yaml"))
            && candidate.parent() == parent_of(path).canonicalize().ok().as_deref();
        if own_file {
            let _ = fs::remove_file(candidate);
        }
    }
    Ok(json!({"schema":1,"ok":true,"nodes":nodes.len(),"skipped":skipped}))
}

#[cfg(windows)]
fn running_apps() -> Result<Vec<String>> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
    };
    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
    fn session(pid: u32) -> Option<u32> {
        let mut value = 0;
        (unsafe { ProcessIdToSessionId(pid, &mut value) } != 0).then_some(value)
    }
    let user_session = session(std::process::id()).context("无法识别当前 Windows 会话")?;
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    ensure!(raw != INVALID_HANDLE_VALUE, "无法读取运行中的应用");
    let snapshot = Handle(raw);
    // Toolhelp writes a POD structure supplied with its byte size.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut next = unsafe { Process32FirstW(snapshot.0, &mut entry) };
    let mut path = vec![0u16; 32768];
    let os_prefix = env::var("SystemRoot").ok().map(|p| p.to_lowercase() + "\\");
    let mut results = Vec::new();
    while next != 0 {
        let pid = entry.th32ProcessID;
        if pid != 0 && session(pid) == Some(user_session) {
            let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            if !raw.is_null() {
                let process = Handle(raw);
                let mut len = path.len() as u32;
                if unsafe { QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut len) }
                    != 0
                {
                    if let Ok(name) = String::from_utf16(&path[..len as usize]) {
                        if !os_prefix
                            .as_ref()
                            .is_some_and(|p| name.to_lowercase().starts_with(p))
                        {
                            results.push(name);
                        }
                    }
                }
            }
        }
        next = unsafe { Process32NextW(snapshot.0, &mut entry) };
    }
    Ok(results)
}

#[cfg(target_os = "linux")]
fn running_apps() -> Result<Vec<String>> {
    use std::{collections::BTreeSet, os::fd::AsRawFd, os::unix::fs::MetadataExt};

    // Inventory only; don't inspect command lines, environments, or another
    // user's executable. The open proc directory anchors a PID across exit/reuse.
    let owner = fs::metadata("/proc/self").context("cannot read current process owner")?.uid();
    let own_executable = fs::read_link("/proc/self/exe").context("executable inventory unavailable")?;
    let mut paths = BTreeSet::new();
    for entry in fs::read_dir("/proc").context("executable inventory unavailable")?.flatten() {
        if !entry
            .file_name()
            .to_str()
            .is_some_and(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        let pid_dir = entry.path();
        if !fs::metadata(&pid_dir).is_ok_and(|m| m.uid() == owner) {
            continue;
        }
        let Ok(dir) = fs::File::open(pid_dir) else {
            continue;
        };
        if !dir.metadata().is_ok_and(|m| m.uid() == owner) {
            continue;
        }
        let Ok(exe) = fs::read_link(format!("/proc/self/fd/{}/exe", dir.as_raw_fd())) else {
            continue;
        };
        if exe == own_executable || !exe.is_absolute() {
            continue;
        }
        let Some(path) = exe.to_str().filter(|path| {
            path.len() <= 4096 && !path.chars().any(char::is_control) && !path.ends_with(" (deleted)")
        }) else {
            continue;
        };
        paths.insert(path.to_owned());
    }
    Ok(paths.into_iter().collect())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn running_apps() -> Result<Vec<String>> {
    anyhow::bail!("running application inventory is unavailable on this platform")
}
