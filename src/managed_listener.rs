//! A user-owned loopback session, independent from transparent application capture.
//! Ownership is a held OS file lock, not a PID/port guess. Only its host can stop its core.
use anyhow::{Context, Result, bail, ensure};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    Local,
    ProxyIngress,
}

impl Scope {
    fn from_port(port: Option<u16>) -> Self {
        if port.is_some() { Self::ProxyIngress } else { Self::Local }
    }

    pub(crate) fn suffix(self, suffix: &str) -> String {
        match self {
            Self::Local => suffix.into(),
            Self::ProxyIngress => format!("{suffix}.proxy-ingress"),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Local => "managed_loopback",
            Self::ProxyIngress => "explicit_proxy_ingress",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    id: String,
    phase: String,
    port: u16,
    controller: String,
    browser: Option<String>,
    #[serde(default)]
    revision: Option<String>,
    #[serde(default)]
    error: Option<String>,
}
fn side(p: &Path, scope: Scope, suffix: &str) -> Result<PathBuf> {
    let mut n = p
        .file_name()
        .context("invalid_listener_profile")?
        .to_os_string();
    n.push(scope.suffix(suffix));
    Ok(p.with_file_name(n))
}
fn read(p: &Path, scope: Scope) -> Result<Option<Record>> {
    let f = match File::open(side(p, scope, ".listener.json")?) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut b = Vec::new();
    f.take(4097).read_to_end(&mut b)?;
    ensure!(b.len() <= 4096, "invalid_listener_record");
    let r: Record = serde_json::from_slice(&b)?;
    ensure!(valid(&r.id), "invalid_listener_session");
    Ok(Some(r))
}
fn save(p: &Path, scope: Scope, r: &Record) -> Result<()> {
    crate::desktop::write_private(&side(p, scope, ".listener.json")?, &serde_json::to_vec(r)?)
}
fn valid(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|v| v.is_ascii_hexdigit())
}
fn token() -> Result<String> {
    let mut v = [0u8; 16];
    SystemRandom::new()
        .fill(&mut v)
        .map_err(|_| anyhow::anyhow!("listener_entropy_unavailable"))?;
    Ok(v.iter().map(|b| format!("{b:02x}")).collect())
}
fn lock(p: &Path, scope: Scope, suffix: &str) -> Result<File> {
    fs::create_dir_all(p.parent().context("invalid_listener_profile")?)?;
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(side(p, scope, suffix)?)?;
    f.try_lock()
        .map_err(|_| anyhow::anyhow!("listener_operation_busy"))?;
    Ok(f)
}
fn held(p: &Path, scope: Scope) -> Result<bool> {
    let f = match File::open(side(p, scope, ".listener-owner.lock")?) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    match f.try_lock_shared() {
        Ok(()) => Ok(false),
        Err(std::fs::TryLockError::WouldBlock) => Ok(true),
        Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
    }
}
fn stop_path(p: &Path, scope: Scope) -> Result<PathBuf> {
    side(p, scope, ".listener-stop")
}
fn cancelled(p: &Path, scope: Scope, id: &str) -> bool {
    let Ok(path) = stop_path(p, scope) else { return true };
    let Ok(file) = File::open(path) else {
        return false;
    };
    let mut bytes = Vec::with_capacity(33);
    file.take(33).read_to_end(&mut bytes).is_err() || bytes == id.as_bytes()
}
pub struct Host<'a> {
    p: &'a Path,
    r: Record,
    expected: Option<String>,
    ingress_port: Option<u16>,
    _lock: File,
}
impl Host<'_> {
    pub(crate) fn scope(&self) -> Scope {
        Scope::from_port(self.ingress_port)
    }
    pub(crate) fn ingress_port(&self) -> Option<u16> {
        self.ingress_port
    }
    pub fn cancelled(&self) -> bool {
        cancelled(self.p, self.scope(), &self.r.id)
    }
    pub fn accept_profile(&mut self, profile: Option<&crate::browser::Profile>) -> Result<()> {
        if self.scope() == Scope::ProxyIngress {
            ensure!(profile.is_none(), "invalid_proxy_ingress_scope");
            self.r.revision = Some(crate::config::PROXY_INGRESS_REVISION.into());
            return Ok(());
        }
        self.r.revision = profile
            .map(|p| crate::profile_ops::revision(&p.clone().normalized()?))
            .transpose()?;
        if let Some(expected) = self.expected.as_ref() {
            ensure!(
                self.r.revision.as_ref() == Some(expected),
                "browser_profile_changed"
            );
        }
        Ok(())
    }
    pub fn ready(&mut self, port: u16, controller: String) -> Result<()> {
        ensure!(!self.cancelled(), "listener_cancelled");
        self.r.phase = "ready".into();
        self.r.port = port;
        self.r.controller = controller;
        save(self.p, self.scope(), &self.r)
    }
}
pub fn serve(
    p: &Path,
    id: String,
    browser: Option<String>,
    expected: Option<String>,
    ingress_port: Option<u16>,
) -> Result<Value> {
    ensure!(valid(&id), "invalid_listener_session");
    ensure!(ingress_port.is_none() || (browser.is_none() && expected.is_none()), "invalid_proxy_ingress_scope");
    let scope = Scope::from_port(ingress_port);
    let owner = lock(p, scope, ".listener-owner.lock")?;
    let mut h = Host {
        p,
        r: Record {
            id,
            phase: "starting".into(),
            port: 0,
            controller: String::new(),
            browser: browser.clone(),
            error: None,
            revision: None,
        },
        expected,
        ingress_port,
        _lock: owner,
    };
    save(p, scope, &h.r)?;
    let outcome = (|| {
        ensure!(!h.cancelled(), "listener_cancelled");
        #[cfg(windows)]
        bind_windows_job()?;
        let live = scope == Scope::Local && crate::sources::configured(p)?;
        crate::execute_with(
            crate::Args {
                config: Some(p.into()),
                cmd: crate::Cmd::Run {
                    tun: false,
                    browser_profile: browser,
                    diagnostics: true,
                    live_nodes: live,
                },
            },
            Some(&mut h),
        )
    })();
    let stopped = outcome.is_ok() || h.cancelled();
    h.r.phase = if stopped { "stopped" } else { "failed" }.into();
    h.r.error = outcome
        .as_ref()
        .err()
        .filter(|_| !stopped)
        .map(|e| reason(e).into());
    h.r.controller.clear();
    save(p, scope, &h.r)?;
    outcome?;
    Ok(json!({"schema":1,"ok":true}))
}
// Never expose filesystem paths, upstream credentials or unreviewed engine errors.
fn reason(e: &anyhow::Error) -> &'static str {
    let s = e.to_string();
    match s.as_str() {
        "proxy_ingress_requires_distinct_port" => return "proxy_ingress_requires_distinct_port",
        "invalid_proxy_ingress_port" => return "invalid_proxy_ingress_port",
        "proxy_ingress_udp_port_busy" => return "proxy_ingress_udp_port_busy",
        "proxy_ingress_policy_unverified" => return "proxy_ingress_policy_unverified",
        _ => (),
    }
    if s == "browser_profile_changed" {
        "browser_profile_changed"
    } else if s.contains("监听端口已占用") {
        "port_busy"
    } else if s.contains("无法运行 Mihomo") || s.contains("无法启动 Mihomo") {
        "engine_unavailable"
    } else if s.contains("Mihomo 拒绝") {
        "engine_rejected_config"
    } else if s.contains("unknown browser profile") {
        "unknown_browser_profile"
    } else if s.contains("node") || s.contains("节点") || s.contains("订阅") {
        "source_not_ready"
    } else if s.contains("启动后退出") || s.contains("意外退出") {
        "engine_exited"
    } else if s.contains("无法解析") {
        "invalid_config"
    } else {
        "listener_start_failed"
    }
}
fn unavailable(scope: Scope, phase: &str) -> Value {
    json!({"scope":scope.label(),"state":phase,"running":false,"app_capture":false,"tun":false})
}

fn view(p: &Path, scope: Scope) -> Result<Value> {
    let owner = held(p, scope)?;
    let r = read(p, scope)?;
    let mut v = unavailable(scope, "stopped");
    let Some(r) = r else {
        if owner {
            v["state"] = json!("starting")
        };
        return Ok(v);
    };
    let s = if !owner {
        match r.phase.as_str() {
            "failed" => "failed",
            "starting" | "ready" => "owner_lost",
            _ => "stopped",
        }
    } else if r.phase == "ready" && r.port > 0 && r.controller.len() == 64 {
        if crate::diagnostics::verify_listener(p, scope, &r.controller, r.port) {
            "running"
        } else {
            "unverified"
        }
    } else if r.phase == "starting" {
        "starting"
    } else {
        "stopping"
    };
    v["state"] = json!(s);
    v["running"] = json!(s == "running");
    if owner {
        v["session"] = json!(r.id);
        if scope == Scope::Local {
            v["browser_profile"] = json!(r.browser);
            v["browser_revision"] = json!(r.revision);
        }
    }
    if s == "running" {
        v["host"] = json!("127.0.0.1");
        v["port"] = json!(r.port);
        if scope == Scope::ProxyIngress {
            v["policy_revision"] = json!(r.revision);
            v["default_route"] = json!("proxy_or_reject");
        }
    }
    if s == "failed" {
        v["error"] = json!(r.error);
    }
    Ok(v)
}
/// Exclude cooperative listener replacement while consuming an attested browser
/// session. The returned PAC still isn't a claim that a browser has adopted it.
pub(crate) fn with_browser_session<T>(
    path: &Path,
    id: &str,
    revision: &str,
    session: &str,
    f: impl FnOnce(u16) -> Result<T>,
) -> Result<T> {
    ensure!(valid(session), "listener_session_changed");
    let _op = lock(path, Scope::Local, ".listener-op.lock")?;
    let active = view(path, Scope::Local)?;
    ensure!(
        active["scope"] == "managed_loopback"
            && active["state"] == "running"
            && active["running"] == true
            && active["app_capture"] == false
            && active["tun"] == false
            && active["host"] == "127.0.0.1",
        "browser_listener_not_verified"
    );
    ensure!(active["session"] == session, "listener_session_changed");
    ensure!(active["browser_profile"] == id, "browser_listener_profile_changed");
    ensure!(active["browser_revision"] == revision, "browser_profile_changed");
    let port = active["port"]
        .as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .filter(|n| *n >= 1024)
        .ok_or_else(|| anyhow::anyhow!("browser_listener_not_verified"))?;
    f(port)
}
pub fn snapshot(p: &Path) -> Value {
    view(p, Scope::Local).unwrap_or_else(|_| unavailable(Scope::Local, "unverified"))
}
fn reply(scope: Scope, v: Value) -> Value {
    let key = if scope == Scope::Local { "local_listener" } else { "proxy_ingress" };
    let mut out = json!({"schema":1,"ok":true});
    out[key] = v;
    out
}
fn scoped_status(p: &Path, scope: Scope) -> Value {
    reply(scope, view(p, scope).unwrap_or_else(|_| unavailable(scope, "unverified")))
}
pub fn status(p: &Path) -> Value {
    scoped_status(p, Scope::Local)
}
pub fn ingress_status(p: &Path) -> Value {
    scoped_status(p, Scope::ProxyIngress)
}
pub fn start(p: &Path, browser: Option<String>, expected: Option<String>) -> Result<Value> {
    start_scoped(p, browser, expected, None)
}
pub fn ingress_start(p: &Path, port: u16) -> Result<Value> {
    ensure!(port >= 1024, "invalid_proxy_ingress_port");
    start_scoped(p, None, None, Some(port))
}
fn start_scoped(p: &Path, browser: Option<String>, expected: Option<String>, ingress_port: Option<u16>) -> Result<Value> {
    let scope = Scope::from_port(ingress_port);
    let _op = lock(p, scope, ".listener-op.lock")?;
    if let Some(ref s) = browser {
        ensure!(
            s.len() <= 64
                && !s.is_empty()
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)),
            "invalid_browser_profile"
        );
    }
    if let Some(ref rev) = expected {
        ensure!(
            browser.is_some() && rev.len() == 64 && rev.bytes().all(|c| c.is_ascii_hexdigit()),
            "invalid_browser_revision"
        );
    }
    if held(p, scope)? {
        let v = view(p, scope)?;
        ensure!(v["state"] == "running", "listener_already_owned");
        if let Some(port) = ingress_port {
            ensure!(v["port"].as_u64() == Some(u64::from(port)), "stop_proxy_ingress_before_changing_port");
        } else {
            ensure!(
                v["browser_profile"] == json!(browser),
                "stop_current_listener_before_switching_policy"
            );
            if let Some(rv) = expected {
                ensure!(v["browser_revision"] == rv, "browser_profile_changed");
            }
        }
        return Ok(reply(scope, v));
    }
    let id = token()?;
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("--config")
        .arg(p)
        .args(["desktop", "listener-host", &id]);
    if let Some(s) = browser {
        command.arg("--browser-profile").arg(s);
    }
    if let Some(s) = expected {
        command.arg("--if-profile-revision").arg(s);
    }
    if let Some(port) = ingress_port {
        command.arg("--proxy-ingress-port").arg(port.to_string());
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    // Even with all three child streams set to NUL, Windows can pass through other
    // inheritable handles. Don't let the persistent host retain this short-lived CLI's
    // redirected stdout/stderr/stdin (the GUI waits for EOF on its reply pipe).
    #[cfg(windows)]
    let startup_stdio = StdioInheritance::suspend()?;
    let mut child = command.spawn().context("listener_host_launch_failed")?;
    #[cfg(windows)]
    drop(startup_stdio);
    let start = Instant::now();
    loop {
        match read(p, scope)? {
            Some(ref r) if r.id == id && r.phase == "ready" => {
                let v = view(p, scope)?;
                if v["state"] == "running" && v["session"] == id {
                    return Ok(reply(scope, v));
                }
            }
            Some(ref r) if r.id == id && r.phase == "failed" => {
                bail!("{}", r.error.as_deref().unwrap_or("listener_start_failed"))
            }
            _ => (),
        }
        if child.try_wait()?.is_some() {
            let r = read(p, scope)?;
            bail!(
                "{}",
                r.filter(|r| r.id == id)
                    .and_then(|r| r.error)
                    .unwrap_or_else(|| "listener_start_failed".into())
            )
        }
        if start.elapsed() > Duration::from_secs(17) {
            crate::desktop::write_private(&stop_path(p, scope)?, id.as_bytes())?;
            bail!("listener_start_timeout_cancelled")
        }
        thread::sleep(Duration::from_millis(90));
    }
}
pub fn stop(p: &Path, expected: Option<&str>) -> Result<Value> {
    stop_scoped(p, Scope::Local, expected)
}
pub fn ingress_stop(p: &Path, expected: &str) -> Result<Value> {
    ensure!(valid(expected), "listener_session_changed");
    stop_scoped(p, Scope::ProxyIngress, Some(expected))
}
fn stop_scoped(p: &Path, scope: Scope, expected: Option<&str>) -> Result<Value> {
    let _op = lock(p, scope, ".listener-op.lock")?;
    if !held(p, scope)? {
        return Ok(scoped_status(p, scope));
    }
    let r = read(p, scope)?.context("listener_starting")?;
    if let Some(id) = expected {
        ensure!(valid(id) && id == r.id, "listener_session_changed");
    }
    crate::desktop::write_private(&stop_path(p, scope)?, r.id.as_bytes())?;
    let start = Instant::now();
    while held(p, scope)? {
        ensure!(
            start.elapsed() < Duration::from_secs(8),
            "listener_stop_unconfirmed"
        );
        thread::sleep(Duration::from_millis(80));
    }
    let after = read(p, scope)?.context("listener_stop_unconfirmed")?;
    ensure!(
        after.id == r.id && after.phase == "stopped",
        "listener_stop_unconfirmed"
    );
    Ok(scoped_status(p, scope))
}

#[cfg(windows)]
struct StdioInheritance(Vec<windows_sys::Win32::Foundation::HANDLE>);

#[cfg(windows)]
impl StdioInheritance {
    fn suspend() -> Result<Self> {
        use windows_sys::Win32::{
            Foundation::{GetHandleInformation, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation},
            System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
        };
        let mut guard = Self(Vec::with_capacity(3));
        for std in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // These handles are borrowed from the CLI's own process table, never closed.
            let handle = unsafe { GetStdHandle(std) };
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                continue;
            }
            let mut flags = 0;
            ensure!(
                unsafe { GetHandleInformation(handle, &mut flags) } != 0,
                "listener_host_stdio_unavailable"
            );
            if flags & HANDLE_FLAG_INHERIT != 0 {
                ensure!(
                    unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } != 0,
                    "listener_host_stdio_unavailable"
                );
                guard.0.push(handle);
            }
        }
        Ok(guard)
    }
}

#[cfg(windows)]
impl Drop for StdioInheritance {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
        for &handle in &self.0 {
            // Restore this process's original flag after spawn (also on error).
            unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT); }
        }
    }
}

#[cfg(windows)]
fn bind_windows_job() -> Result<()> {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::{JobObjects::*, Threading::GetCurrentProcess},
    };
    // Assign the host BEFORE either validator or engine is created. Non-inheritable job
    // handle closes with the host, ending only its own descendants, even on forced exit.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        ensure!(!job.is_null(), "listener_job_unavailable");
        let mut lim: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        lim.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&lim as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&lim) as u32,
        ) == 0
            || AssignProcessToJobObject(job, GetCurrentProcess()) == 0
        {
            CloseHandle(job);
            bail!("listener_job_unavailable");
        }
        // Deliberately left live to PROCESS exit; closing a last handle to this job
        // would terminate the host before it can commit its final status.
    }
    Ok(())
}

/// On Linux a killed supervisor must not leave a listening engine alive.
pub fn bind_child(command: &mut Command) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        unsafe extern "C" {
            fn prctl(opt: std::ffi::c_int, ...) -> std::ffi::c_int;
            fn getppid() -> std::ffi::c_int;
        }
        let parent = std::process::id();
        unsafe {
            command.pre_exec(move || {
                if prctl(1, 9i32, 0usize, 0usize, 0usize) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if getppid() as u32 != parent {
                    return Err(std::io::Error::from_raw_os_error(3));
                }
                Ok(())
            });
        }
    }
    let _ = command;
    Ok(())
}
