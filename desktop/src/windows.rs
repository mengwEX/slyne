use anyhow::{Context, Result, bail, ensure};
use std::{
    ffi::OsStr,
    io,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LocalFree},
    Security::{
        Authorization::ConvertSidToStringSidW, GetTokenInformation, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    },
    System::{
        Registry::{
            HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
        },
        Threading::{
            CreateMutexW, GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken,
            WaitForSingleObject,
        },
    },
    UI::{
        Shell::{IsUserAnAdmin, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
        WindowsAndMessaging::SW_SHOWNORMAL,
    },
};

pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}

pub struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

pub fn instance(channel: &str, handoff: bool) -> Result<Handle> {
    let name = if channel == "Slyne.PacketFilter" {
        wide(r"Local\Slyne.PacketFilter")
    } else {
        wide(format!(r"Local\{channel}.Desktop"))
    };
    let until = Instant::now()
        + if handoff {
            Duration::from_secs(15)
        } else {
            Duration::ZERO
        };
    loop {
        let mutex = Handle(unsafe { CreateMutexW(null(), 0, name.as_ptr()) });
        ensure!(!mutex.0.is_null(), "无法创建 Slyne 进程锁");
        if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
            return Ok(mutex);
        }
        if Instant::now() >= until {
            bail!("Slyne 已经在运行。请打开已有窗口或托盘图标。");
        }
        drop(mutex);
        thread::sleep(Duration::from_millis(75));
    }
}

pub fn admin() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

pub fn user_sid() -> Result<String> {
    let mut token = Handle(null_mut());
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token.0) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    let mut bytes = 0;
    unsafe { GetTokenInformation(token.0, TokenUser, null_mut(), 0, &mut bytes) };
    ensure!(
        bytes >= std::mem::size_of::<TOKEN_USER>() as u32,
        "无法读取 Windows 用户标识"
    );
    let mut buf = vec![0usize; (bytes as usize).div_ceil(std::mem::size_of::<usize>())];
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            buf.as_mut_ptr().cast(),
            bytes,
            &mut bytes,
        )
    } == 0
    {
        return Err(io::Error::last_os_error().into());
    }
    let mut string = null_mut();
    unsafe {
        let user = &*buf.as_ptr().cast::<TOKEN_USER>();
        if ConvertSidToStringSidW(user.User.Sid, &mut string) == 0 {
            return Err(io::Error::last_os_error().into());
        }
        let len = (0..).position(|i| *string.add(i) == 0).unwrap_or_default();
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(string, len));
        LocalFree(string.cast());
        Ok(sid)
    }
}

pub fn shell(file: impl AsRef<OsStr>, args: &str, elevate: bool, wait: bool) -> Result<u32> {
    let file = wide(file);
    let args = wide(args);
    let runas = wide("runas");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: if elevate { runas.as_ptr() } else { null() },
        lpFile: file.as_ptr(),
        lpParameters: args.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..unsafe { std::mem::zeroed() }
    };
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(1223) {
            bail!("已取消 Windows 授权。");
        }
        return Err(error.into());
    }
    let process = Handle(info.hProcess);
    if !wait {
        return Ok(0);
    }
    ensure!(!process.0.is_null(), "安装程序未返回进程句柄");
    let mut exit = 1;
    unsafe {
        WaitForSingleObject(process.0, INFINITE);
        ensure!(
            GetExitCodeProcess(process.0, &mut exit) != 0,
            "无法读取安装结果"
        );
    }
    Ok(exit)
}

pub fn system_bin(file: &str) -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("SystemRoot").context("无法找到 Windows 系统目录")?)
            .join("System32")
            .join(file),
    )
}

pub fn run_msi(path: &Path, wait: bool) -> Result<u32> {
    shell(
        system_bin("msiexec.exe")?,
        &format!("/i \"{}\" /norestart", path.display()),
        wait,
        wait,
    )
}

fn registry_dword(
    root: windows_sys::Win32::System::Registry::HKEY,
    key: &str,
    name: &str,
) -> Option<u32> {
    let (key, name) = (wide(key), wide(name));
    let mut value = 0u32;
    let mut length = 4u32;
    let result = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut value as *mut u32).cast(),
            &mut length,
        )
    };
    (result == 0 && length == 4).then_some(value)
}

pub fn driver_installed() -> bool {
    registry_dword(
        HKEY_LOCAL_MACHINE,
        r"SYSTEM\CurrentControlSet\Services\ndisrd",
        "Type",
    ) == Some(1)
        && system_bin(r"drivers\ndisrd.sys").is_ok_and(|p| p.is_file())
}

pub fn runtime_installed() -> bool {
    registry_dword(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64",
        "Installed",
    ) == Some(1)
}

pub fn internet_proxy() -> Option<String> {
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    if registry_dword(HKEY_CURRENT_USER, KEY, "ProxyEnable") != Some(1) {
        return None;
    }
    let (key, name) = (wide(KEY), wide("ProxyServer"));
    let mut buffer = [0u16; 2048];
    let mut size = (buffer.len() * 2) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if result != 0 {
        return None;
    }
    let text = String::from_utf16(&buffer[..(size as usize / 2).saturating_sub(1)]).ok()?;
    let text = if text.contains('=') {
        text.split(';')
            .find_map(|item| item.strip_prefix("https="))?
            .to_owned()
    } else {
        text
    };
    if text.contains("://") {
        Some(text)
    } else {
        Some(format!("http://{text}"))
    }
}

pub fn alert(message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MessageBoxW};
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(message).as_ptr(),
            wide("Slyne").as_ptr(),
            MB_ICONINFORMATION,
        )
    };
}

pub fn running() -> Result<Vec<String>> {
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
    };
    let mut paths = std::collections::BTreeMap::new();
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    ensure!(snapshot != INVALID_HANDLE_VALUE, "无法枚举运行中的应用");
    let snapshot = Handle(snapshot);
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) };
    let excluded = system_bin("")?.to_string_lossy().to_ascii_lowercase();
    while more != 0 {
        let process = Handle(unsafe {
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID)
        });
        if !process.0.is_null() {
            let mut text = [0u16; 4096];
            let mut length = text.len() as u32;
            if unsafe { QueryFullProcessImageNameW(process.0, 0, text.as_mut_ptr(), &mut length) }
                != 0
            {
                let path = String::from_utf16_lossy(&text[..length as usize]);
                let key = path.to_ascii_lowercase();
                if key.ends_with(".exe") && !key.starts_with(&excluded) {
                    paths.entry(key).or_insert(path);
                }
            }
        }
        more = unsafe { Process32NextW(snapshot.0, &mut entry) };
    }
    let mut out: Vec<_> = paths.into_values().collect();
    out.sort_by_key(|path| {
        Path::new(path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase()
    });
    Ok(out)
}
