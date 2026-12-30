//! Windows-only identity check used by Slyne and the optional ProxiFyre build.
//! The installed executable name is shared by other COM servers. Only the
//! current logon session's real WSL device host should receive the alias.
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

type Handle = *mut c_void;

// Exists only while a user requests a WSL connection check. No addresses or
// packet data cross this boundary, only the fact that a TCP/443 SYN was redirected.
pub const PROBE_EVENT: &str = r"Local\Slyne.WslHttpsProbe.v1";

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
    fn GetCurrentProcessId() -> u32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn CloseHandle(process: Handle) -> i32;
    fn K32EnumProcessModules(
        process: Handle,
        modules: *mut Handle,
        bytes: u32,
        needed: *mut u32,
    ) -> i32;
    fn K32GetModuleFileNameExW(process: Handle, module: Handle, path: *mut u16, cap: u32) -> u32;
    fn CompareStringOrdinal(
        a: *const u16,
        len_a: i32,
        b: *const u16,
        len_b: i32,
        ignore_case: i32,
    ) -> i32;
}

struct Process(Handle);
impl Drop for Process {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn same_path(process: Handle, module: Handle, path: &std::path::Path) -> bool {
    let mut buf = [0u16; 1024];
    let len =
        unsafe { K32GetModuleFileNameExW(process, module, buf.as_mut_ptr(), buf.len() as u32) }
            as usize;
    if len == 0 || len >= buf.len() {
        return false;
    }
    let expected: Vec<u16> = path.as_os_str().encode_wide().collect();
    len == expected.len()
        && unsafe {
            CompareStringOrdinal(buf.as_ptr(), len as i32, expected.as_ptr(), len as i32, 1) == 2
        }
}

pub fn is_wsl_host(pid: u32) -> bool {
    let (mut session, mut ours) = (0, 0);
    if unsafe { ProcessIdToSessionId(pid, &mut session) } == 0
        || unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut ours) } == 0
        || session != ours
    {
        return false;
    }
    let Some(windows) = std::env::var_os("SystemRoot") else {
        return false;
    };
    let Some(programs) = std::env::var_os("ProgramFiles") else {
        return false;
    };
    let exe = PathBuf::from(windows).join(r"System32\DllHost.exe");
    let library = PathBuf::from(programs).join(r"WSL\wsldevicehost.dll");
    // PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, required by PSAPI to list modules.
    let process = Process(unsafe { OpenProcess(0x0400 | 0x0010, 0, pid) });
    if process.0.is_null() || !same_path(process.0, std::ptr::null_mut(), &exe) {
        return false;
    }
    let mut modules = [std::ptr::null_mut(); 512];
    let bytes = std::mem::size_of_val(&modules) as u32;
    let mut needed = 0;
    if unsafe { K32EnumProcessModules(process.0, modules.as_mut_ptr(), bytes, &mut needed) } == 0
        || needed > bytes
    {
        return false;
    }
    modules
        .iter()
        .take(needed as usize / std::mem::size_of::<Handle>())
        .any(|&module| same_path(process.0, module, &library))
}
