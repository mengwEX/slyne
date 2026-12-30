use crate::{targets, wsl};
use anyhow::{Result, ensure};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
};
use windows_sys::Win32::{
    Foundation::{FILETIME, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
    },
};

#[derive(Serialize)]
pub struct Application {
    pub name: String,
    pub path: String,
    pub distro: Option<String>,
    pub processes: usize,
    pub children: Vec<String>,
}

fn parents() -> Result<HashMap<u32, u32>> {
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    ensure!(raw != INVALID_HANDLE_VALUE, "无法读取运行中的应用");
    let list = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut more = unsafe { Process32FirstW(list.as_raw_handle(), &mut entry) };
    let mut result = HashMap::new();
    while more != 0 {
        result.insert(entry.th32ProcessID, entry.th32ParentProcessID);
        more = unsafe { Process32NextW(list.as_raw_handle(), &mut entry) };
    }
    Ok(result)
}

struct Process {
    path: String,
    started: u64,
}

fn process(pid: u32) -> Option<Process> {
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if raw.is_null() {
        return None;
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut buf = [0u16; 4096];
    let mut len = buf.len() as u32;
    let [mut start, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    if unsafe { QueryFullProcessImageNameW(handle.as_raw_handle(), 0, buf.as_mut_ptr(), &mut len) }
        == 0
        || unsafe {
            GetProcessTimes(
                handle.as_raw_handle(),
                &mut start,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        } == 0
    {
        return None;
    }
    Some(Process {
        path: String::from_utf16(&buf[..len as usize]).ok()?,
        started: (u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime),
    })
}

// Only query images along the interop caller's own live ancestor chain.
// Stop at a missing ancestor or reused PID, never guess from a command line.
#[allow(dead_code)]
pub fn callers() -> Result<Vec<String>> {
    let mut table = parents()?;
    let mut pid = std::process::id();
    let mut last = process(pid).map_or(0, |p| p.started);
    let mut paths = Vec::new();
    while let Some(parent) = table.remove(&pid) {
        let Some(p) = process(parent) else { break };
        if p.started > last {
            break;
        }
        last = p.started;
        paths.push(p.path);
        pid = parent;
    }
    Ok(paths)
}

pub fn selectable(path: &str) -> bool {
    let Some(name) = Path::new(path).file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let name = name.to_lowercase();
    name.ends_with(".exe")
        && !name.starts_with("mihomo")
        && !wsl::launcher(path)
        && !matches!(
            name.as_str(),
            "slyne.exe"
                | "slyne.desktop.exe"
                | "slyne-desktop.exe"
                | "proxifyre.exe"
                | "svchost.exe"
                | "dllhost.exe"
                | "explorer.exe"
        )
}

// A shell or a launcher can start unrelated apps. Do not suggest opting
// the whole terminal, desktop or game library in for a search result.
fn launcher_boundary(parent: &str, child: &str) -> bool {
    let parent = Path::new(parent);
    let child = Path::new(child);
    if parent.parent() == child.parent() {
        return false;
    }
    let name = parent
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    matches!(
        name.as_str(),
        "windowsterminal.exe"
            | "powershell.exe"
            | "pwsh.exe"
            | "cmd.exe"
            | "bash.exe"
            | "steam.exe"
            | "epicgameslauncher.exe"
            | "battle.net.exe"
            | "playnite.desktopapp.exe"
            | "wezterm-gui.exe"
    )
}

#[allow(dead_code)]
pub fn wsl_hosts() -> Result<Vec<u32>> {
    Ok(parents()?
        .keys()
        .copied()
        .filter(|&pid| {
            process(pid).is_some_and(|p| p.path.to_ascii_lowercase().ends_with(r"\dllhost.exe"))
                && crate::wsl_owner::is_wsl_host(pid)
        })
        .collect())
}

pub fn discover() -> Result<Vec<Application>> {
    let parents = parents()?;
    let system = std::env::var("SystemRoot")
        .unwrap_or_else(|_| r"C:\Windows".into())
        .to_lowercase()
        + "\\";
    let processes: HashMap<_, _> = parents
        .keys()
        .filter_map(|&pid| Some((pid, process(pid)?)))
        .collect();
    let allowed = |p: &Process| selectable(&p.path) && !p.path.to_lowercase().starts_with(&system);
    let mut apps = BTreeMap::new();
    for (&pid, p) in &processes {
        if !allowed(p) {
            continue;
        }
        // Keep helpers attached to their actual parent. We only persist the
        // root, so launching a helper independently won't opt it in globally.
        let mut root = p;
        let mut current = pid;
        for _ in 0..64 {
            let Some(&parent) = parents.get(&current) else {
                break;
            };
            let Some(owner) = processes.get(&parent) else {
                break;
            };
            if owner.started > root.started
                || !allowed(owner)
                || launcher_boundary(&owner.path, &root.path)
            {
                break;
            }
            current = parent;
            root = owner;
        }
        let app = apps
            .entry(targets::identity(&root.path))
            .or_insert_with(|| Application {
                name: Path::new(&root.path)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                path: root.path.clone(),
                distro: None,
                processes: 0,
                children: vec![],
            });
        app.processes += 1;
        if p.path != root.path && !app.children.contains(&p.path) {
            app.children.push(p.path.clone());
        }
    }
    let mut out: Vec<_> = apps.into_values().collect();
    for app in &mut out {
        app.children.sort();
    }
    let distros = wsl::registered();
    if !distros.is_empty() {
        out.push(Application {
            name: "WSL".into(),
            distro: Some(distros.join("、")),
            path: String::new(),
            processes: 0,
            children: vec![],
        });
    }
    out.sort_by_key(|a| (std::cmp::Reverse(a.processes), a.name.to_lowercase()));
    Ok(out)
}
