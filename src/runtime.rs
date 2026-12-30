use crate::config::{Plan, Settings};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    io::{self, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub fn strip_links(c: &mut Command) {
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("SLYNE_SUBSCRIPTION_")
        {
            c.env_remove(key);
        }
    }
}
pub fn command(path: &Path) -> Command {
    let mut c = Command::new(path);
    strip_links(&mut c);
    c.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    c
}

pub(crate) struct Worker {
    child: Child,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
}
impl Worker {
    pub(crate) fn start(cmd: &mut Command) -> Result<Self> {
        let mut worker = Self {
            child: cmd.spawn()?,
            #[cfg(windows)]
            job: None,
        };
        #[cfg(windows)]
        {
            worker.job = Some(parent_job(&worker.child)?);
        }
        worker.alive()?;
        Ok(worker)
    }
    pub(crate) fn alive(&mut self) -> Result<()> {
        ensure!(self.child.try_wait()?.is_none(), "后台进程已退出");
        Ok(())
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        // EOF asks the isolated console host to stop ProxiFyre (including
        // its ETW session) before the job is torn down.
        if self.child.stdin.take().is_some() {
            for _ in 0..60 {
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// If the controller is terminated, Windows closes the job and its workers.
#[cfg(windows)]
fn parent_job(child: &Child) -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::*;
    // SAFETY: the handle is owned exactly once, and both the structure and
    // Child remain live for their synchronous Win32 calls.
    unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() {
            return Err(io::Error::last_os_error().into());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of_val(&limits) as u32,
        ) == 0
            || AssignProcessToJobObject(raw, child.as_raw_handle()) == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        Ok(job)
    }
}

// A private console lets Topshelf handle Ctrl+C and release the process
// trace without ever sending console events to the user's shell.
#[cfg(windows)]
pub fn host(limited: bool) -> Result<()> {
    use windows_sys::Win32::System::Console::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
    let mut ids = [0u32; 3];
    // SAFETY: the passed buffer holds exactly three process ids.
    let isolated = unsafe { GetConsoleProcessList(ids.as_mut_ptr(), 3) } == 1;
    ensure!(
        isolated && ids[0] == std::process::id(),
        "过滤器需要独立控制台"
    );
    // SAFETY: the process-list check above proves this is our own console.
    unsafe {
        let window = GetConsoleWindow();
        if !window.is_null() {
            ShowWindow(window, SW_HIDE);
        }
    }
    ctrlc::set_handler(|| {})?;
    // Start only once the supervisor has placed us in its private job.
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    ensure!(line.trim() == "start", "缺少启动信号");
    let mut cmd = Command::new(std::env::current_dir()?.join("ProxiFyre.exe"));
    if limited {
        cmd.arg("--allow-not-admin");
    }
    let mut filter = cmd.stdin(Stdio::null()).spawn()?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = io::stdin().read_line(&mut String::new());
        let _ = tx.send(());
    });
    while rx.recv_timeout(Duration::from_secs(1)).is_err() {
        ensure!(filter.try_wait()?.is_none(), "过滤器退出");
    }
    // SAFETY: only this host and its own worker share the private console.
    if unsafe { GetConsoleProcessList(ids.as_mut_ptr(), 3) } == 2 && ids.contains(&filter.id()) {
        unsafe {
            GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0);
        }
    }
    filter.wait()?;
    Ok(())
}

fn stage_filter(s: &Settings, plan: &Plan, dir: &Path, live_parents: bool) -> Result<PathBuf> {
    // The console engine reads app-config.json next to its executable.
    // Never replace an existing installation's service config or log policy.
    let exe = s
        .proxifyre
        .canonicalize()
        .context("请选择 ProxiFyre 2.11.0 便携版中的 ProxiFyre.exe")?;
    let src = exe.parent().context("无效的 ProxiFyre 目录")?;
    ensure!(
        exe.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("ProxiFyre.exe")),
        "请选择 ProxiFyre.exe"
    );
    let wsl = plan.0.iter().find_map(|r| r.wsl_scope.as_deref());
    #[cfg(windows)]
    if let Some(scope) = wsl {
        let mode = crate::wsl::host_mode(scope)?;
        ensure!(
            matches!(mode.as_str(), "consomme" | "virtioproxy"),
            "WSL 当前使用 {mode} 网络，暂不支持 Windows 宿主接管。可停用 WSL 后启动其余应用。"
        );
        ensure!(
            !crate::inventory::wsl_hosts()?.is_empty(),
            "无法确认 WSL 专用网络宿主，未接管其他系统进程"
        );
    }
    for file in [
        "ProxiFyre.exe",
        "ProxiFyre.exe.config",
        "ProxiFyre.Configuration.dll",
        "Newtonsoft.Json.dll",
        "NLog.dll",
        "socksify.dll",
        "Topshelf.dll",
    ] {
        let input = if file == "socksify.dll" && (wsl.is_some() || live_parents) {
            let module = std::env::current_exe()?.with_file_name("Slyne.WslFilter.dll");
            ensure!(module.is_file(), "缺少应用过滤组件，请使用完整安装包");
            module
        } else {
            src.join(file)
        };
        fs::copy(input, dir.join(file))
            .with_context(|| format!("便携版组件缺失或无法读取 · {file}"))?;
    }
    fs::write(
        dir.join("app-config.json"),
        serde_json::to_vec(&plan.redirector())?,
    )?;
    fs::write(dir.join("NLog.config"), include_str!("filter-log.xml"))?;
    Ok(dir.join("ProxiFyre.exe"))
}

fn filter_ready(dir: &Path, count: usize, tree_routes: usize) -> Result<bool> {
    let Ok(marker) = fs::read_to_string(dir.join("startup.log")) else {
        return Ok(false);
    };
    if !marker.contains("ProxiFyre Service is running...") {
        return Ok(false);
    }
    ensure!(
        marker.matches("Successfully associated ").count() == count,
        "进程过滤器未确认全部应用，已停止"
    );
    if tree_routes > 0 {
        ensure!(
            !marker.contains("is DISABLED") && !marker.contains("stopped unexpectedly"),
            "进程树跟踪失败，请检查管理员权限和 ETW 会话"
        );
        ensure!(
            marker.matches("includeChildren is set for ").count() == tree_routes,
            "过滤器未确认全部子进程规则"
        );
        return Ok(marker.contains("Slyne live parent lookup enabled")
            || marker.contains("Process tree tracking for includeChildren rules is running"));
    }
    Ok(true)
}

pub fn run(
    s: &Settings,
    plan: &Plan,
    mut core: Command,
    dir: &Path,
    local: bool,
    stdio: bool,
    report: serde_json::Value,
    desktop_root: Option<&Path>,
    meter: Option<crate::traffic::Meter>,
) -> Result<()> {
    #[cfg(windows)]
    let session = desktop_root
        .map(crate::session::Session::claim)
        .transpose()?;
    #[cfg(not(windows))]
    let _ = desktop_root;
    let (stop, signal) = mpsc::channel();
    let ctrl = stop.clone();
    ctrlc::set_handler(move || {
        let _ = ctrl.send(());
    })?;
    if stdio {
        let controller = meter.clone().filter(|_| s.independent);
        thread::spawn(move || {
            loop {
                let mut line = String::new();
                if !matches!(io::stdin().read_line(&mut line),Ok(n) if n>0) {
                    break;
                }
                let Some(controller) = &controller else { break };
                let Ok(changes) = serde_json::from_str::<Vec<(usize, usize, usize)>>(&line) else {
                    break;
                };
                let success = controller.switch(&changes);
                println!("{}", serde_json::json!({"switched":success}));
            }
            let _ = stop.send(());
        });
    }
    let mut sockets: Vec<_> = plan
        .0
        .iter()
        .map(|r| SocketAddrV4::new(Ipv4Addr::LOCALHOST, r.port))
        .collect();
    if let Some(port) = report["desktop_port"]
        .as_u64()
        .and_then(|p| u16::try_from(p).ok())
    {
        let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
        if !sockets.contains(&address) {
            sockets.push(address);
        }
    }
    for addr in &sockets {
        let msg = || format!("本地端口 {} 已被占用，请调整起始端口", addr.port());
        drop(TcpListener::bind(addr).with_context(msg)?);
        drop(UdpSocket::bind(addr).with_context(msg)?);
    }
    #[cfg(windows)]
    let limited = unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() } == 0;
    #[cfg(not(windows))]
    let limited = false;
    let trees = plan.0.iter().filter(|r| r.include_children).count();
    let filter = if local || !plan.requires_filter() {
        None
    } else {
        Some(stage_filter(s, plan, dir, limited && trees > 0)?)
    };
    #[cfg(windows)]
    let _capture_lock = if filter.is_some() {
        Some(capture_lock()?)
    } else {
        None
    };
    let mut mihomo = Worker::start(&mut core).context("无法启动 Mihomo")?;
    let start = Instant::now();
    while !sockets
        .iter()
        .all(|addr| TcpStream::connect_timeout(&(*addr).into(), Duration::from_millis(80)).is_ok())
    {
        mihomo.alive().context("Mihomo 启动失败")?;
        ensure!(
            start.elapsed() < Duration::from_secs(12),
            "等待本地代理超时"
        );
        if signal.recv_timeout(Duration::from_millis(80)).is_ok() {
            return Ok(());
        }
    }
    let tree_routes = trees;
    let mut redirector = if let Some(exe) = filter {
        let mut cmd = command(&std::env::current_exe()?);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE;
            // The host must be able to send Ctrl+C to ProxiFyre when the pipe closes.
            cmd.creation_flags(CREATE_NEW_CONSOLE);
        }
        cmd.current_dir(exe.parent().unwrap())
            .arg("filter-host")
            .stdin(Stdio::piped())
            .stderr(Stdio::inherit());
        cmd.env_remove("SLYNE_LIVE_PARENTS")
            .env_remove("SLYNE_WSL_HOST");
        if plan.0.iter().any(|r| r.wsl_scope.is_some()) {
            cmd.env("SLYNE_WSL_HOST", "1");
        }
        if limited {
            cmd.arg("--limited");
            if tree_routes > 0 {
                cmd.env("SLYNE_LIVE_PARENTS", "1");
            }
        }
        let mut child = Worker::start(&mut cmd).context("无法启动 ProxiFyre，请检查便携版组件")?;
        child.child.stdin.as_mut().unwrap().write_all(b"start\n")?;
        let count = plan.0.iter().map(|r| r.filter_targets()).sum();
        let start = Instant::now();
        while !filter_ready(dir, count, tree_routes)? {
            mihomo.alive()?;
            child.alive().context(
                "过滤器启动失败，请在设置中检查驱动和 ProxiFyre，权限不足时可选择「以管理员身份启动」。",
            )?;
            if start.elapsed() > Duration::from_secs(15) {
                bail!("过滤器或子进程识别未就绪。请检查驱动和 ProxiFyre 组件，或尝试管理员模式。");
            }
            if signal.recv_timeout(Duration::from_millis(100)).is_ok() {
                return Ok(());
            }
        }
        Some(child)
    } else {
        None
    };
    #[cfg(windows)]
    if let Some(session) = &session {
        session.publish(&report)?;
    }
    if stdio || desktop_root.is_some() {
        println!("{report}");
        io::stdout().flush()?;
    } else {
        println!(
            "{} · Ctrl+C 停止",
            if local {
                "本地代理已监听，请为应用显式设置代理"
            } else {
                "应用过滤器已启动"
            }
        );
        for r in &plan.0 {
            println!("127.0.0.1:{} · {}", r.port, r.apps.join(", "));
        }
    }
    if let Some(meter) = meter {
        meter.start();
    }
    let mut last_check = Instant::now();
    while signal.recv_timeout(Duration::from_secs(1)).is_err() {
        #[cfg(windows)]
        if session
            .as_ref()
            .is_some_and(|session| session.stop_requested())
        {
            break;
        }
        mihomo.alive().context("Mihomo 意外退出，已停止接管")?;
        if let Some(filter) = redirector.as_mut() {
            filter.alive().context("过滤器意外退出，已停止本地代理")?;
            if !limited && tree_routes > 0 && last_check.elapsed() >= Duration::from_secs(5) {
                last_check = Instant::now();
                let marker = fs::read_to_string(dir.join("startup.log")).unwrap_or_default();
                ensure!(
                    !marker.contains("stopped unexpectedly") && !marker.contains("is DISABLED"),
                    "子进程跟踪意外停止，已关闭代理"
                );
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
fn capture_lock() -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::CreateMutexW,
    };
    let name: Vec<u16> = r"Local\Slyne.PacketFilter"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // SAFETY: the name is NUL terminated and the returned handle is owned once.
    unsafe {
        let raw = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        ensure!(!raw.is_null(), "无法锁定应用过滤器");
        let last_error = GetLastError();
        let handle = OwnedHandle::from_raw_handle(raw);
        ensure!(
            last_error != ERROR_ALREADY_EXISTS,
            "另一个 Slyne 会话正在使用应用过滤器"
        );
        Ok(handle)
    }
}
