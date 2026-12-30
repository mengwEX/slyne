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
    let name = wide(format!(r"Local\{channel}.Desktop"));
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

// Wait in the kernel between directory changes. Profile saves are atomic
// renames. Coalesce a burst and ignore other files such as the session lock.
pub fn watch_profile(root: &Path, mut changed: impl FnMut()) -> Result<()> {
    use windows_sys::Win32::{
        Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
        Storage::FileSystem::*,
    };
    std::fs::create_dir_all(root)?;
    let path = root.join("profile.json");
    let stamp = || {
        std::fs::metadata(&path)
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())))
    };
    let raw = unsafe {
        FindFirstChangeNotificationW(
            wide(root).as_ptr(),
            0,
            FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE,
        )
    };
    if raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error().into());
    }
    let mut last = stamp();
    changed();
    while unsafe { WaitForSingleObject(raw, INFINITE) } == WAIT_OBJECT_0 {
        if unsafe { FindNextChangeNotification(raw) } == 0 {
            break;
        }
        thread::sleep(Duration::from_millis(90));
        let next = stamp();
        if next != last {
            last = next;
            changed();
        }
    }
    unsafe {
        FindCloseChangeNotification(raw);
    }
    Err(io::Error::last_os_error().into())
}

// Read an EXE's icon resources off the UI thread. No application is launched.
pub fn app_icon(path: &str) -> Option<rune::Pixels> {
    use windows_sys::Win32::{
        Graphics::Gdi::*,
        UI::{
            Shell::ExtractIconExW,
            WindowsAndMessaging::{DI_NORMAL, DestroyIcon, DrawIconEx},
        },
    };
    let path = crate::targets::resolve(path)
        .ok()?
        .into_iter()
        .find(|p| Path::new(p).is_file())?;
    let mut icon = null_mut();
    // SAFETY: one HICON and a top-down 32x32 BGRA DIB. The DC releases its
    // bitmap before we delete it, and pixels are copied before teardown.
    unsafe {
        if ExtractIconExW(wide(path).as_ptr(), 0, &mut icon, null_mut(), 1) != 1 || icon.is_null() {
            return None;
        }
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            DestroyIcon(icon);
            return None;
        }
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = 32;
        info.bmiHeader.biHeight = -32;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut data = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut data, null_mut(), 0);
        let mut pixels = None;
        if !bitmap.is_null() {
            let prev = SelectObject(dc, bitmap);
            if !prev.is_null() && !data.is_null() {
                data.cast::<u8>().write_bytes(0, 4096);
                if DrawIconEx(dc, 0, 0, icon, 32, 32, 0, null_mut(), DI_NORMAL) != 0 {
                    GdiFlush();
                    pixels = Some(std::slice::from_raw_parts(data.cast::<u8>(), 4096).to_vec());
                }
                SelectObject(dc, prev);
            }
            DeleteObject(bitmap);
        }
        DeleteDC(dc);
        DestroyIcon(icon);
        let mut pixels = pixels?;
        if !pixels.chunks_exact(4).any(|p| p[3] != 0) {
            return None;
        }
        for p in pixels.chunks_exact_mut(4) {
            p.swap(0, 2);
            let a = u32::from(p[3]);
            if a > 0 && a < 255 {
                for c in &mut p[..3] {
                    *c = (u32::from(*c) * 255 / a).min(255) as u8;
                }
            }
        }
        Some(rune::Pixels::from_rgba(32, 32, pixels))
    }
}

pub fn local_date(seconds: u64, time: bool) -> Option<String> {
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
    };
    let ticks = seconds.checked_add(11644473600)?.checked_mul(10_000_000)?;
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) == 0
        {
            return None;
        }
    }
    let date = format!("{:04}-{:02}-{:02}", local.wYear, local.wMonth, local.wDay);
    Some(if time {
        format!("{date} {:02}:{:02}", local.wHour, local.wMinute)
    } else {
        date
    })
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
