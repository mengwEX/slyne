//! Read-only evidence for an explicitly selected, already-running Windows executable.
//! This never resolves a filter, opens a socket, inspects process memory or installs a driver.
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    path: String,
    pid: u32,
    /// Lowercase hex, not a JSON number: a Windows FILETIME exceeds JavaScript's exact integer range.
    #[serde(default)]
    instance_token: Option<String>,
}

fn ordinary_dos_path(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() > 3
        && b.len() <= 4096
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && b[2] == b'\\'
        && !s.chars().any(char::is_control)
        && !s[3..].contains(['/', ':'])
        && s[3..]
            .split('\\')
            .all(|c| !c.is_empty() && c != "." && c != ".." && !c.ends_with(['.', ' ']))
}

fn valid_token(s: &str) -> bool {
    s.len() == 16
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(crate) fn inspect(input: Request, selected: &[String]) -> Result<Value> {
    ensure!(
        ordinary_dos_path(&input.path),
        "expected a fully spelled, drive-qualified Windows executable path"
    );
    ensure!(input.pid != 0, "expected a nonzero PID");
    ensure!(
        input.instance_token.as_deref().is_none_or(valid_token),
        "invalid instance token"
    );
    // Do not open any process for an unsaved path, including lookalikes and case-fold aliases.
    let (state, token) = if !cfg!(windows) {
        ("unsupported_platform", None)
    } else if !selected.iter().any(|p| p == &input.path) {
        ("not_selected_exactly", None)
    } else {
        observe(&input)
    };
    Ok(json!({
        "schema": 1, "ok": true, "observation": state, "instance_token": token,
        "scope": "one_process_at_observation", "backend": "unavailable",
        "applied_live": false, "flow_observed": false
    }))
}

#[cfg(not(windows))]
fn observe(_: &Request) -> (&'static str, Option<String>) {
    ("unsupported_platform", None)
}

// Fail closed on unknown device namespaces (network redirectors, volume aliases, etc.).
#[cfg(any(windows, test))]
fn local_volume_image(path: &str) -> bool {
    let Some((vol, suffix)) = path
        .strip_prefix(r"\Device\HarddiskVolume")
        .and_then(|s| s.split_once('\\'))
    else {
        return false;
    };
    !vol.is_empty() && vol.bytes().all(|b| b.is_ascii_digit()) && !suffix.is_empty()
}

#[cfg(windows)]
fn observe(req: &Request) -> (&'static str, Option<String>) {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::{
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                GetProcessTimes, OpenProcess, PROCESS_NAME_NATIVE,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
                WaitForSingleObject,
            },
        },
    };
    struct Process(HANDLE);
    impl Drop for Process {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
    fn session(pid: u32) -> Option<u32> {
        let mut id = 0;
        (unsafe { ProcessIdToSessionId(pid, &mut id) } != 0).then_some(id)
    }
    fn image(p: &Process, format: u32) -> Option<String> {
        let mut buf = vec![0u16; 32768];
        let mut length = buf.len() as u32;
        if unsafe { QueryFullProcessImageNameW(p.0, format, buf.as_mut_ptr(), &mut length) } == 0 {
            return None;
        }
        String::from_utf16(buf.get(..length as usize)?).ok()
    }
    fn running(p: &Process) -> Result<(), &'static str> {
        match unsafe { WaitForSingleObject(p.0, 0) } {
            WAIT_TIMEOUT => Ok(()),
            WAIT_OBJECT_0 => Err("process_exited"),
            _ => Err("process_unavailable"),
        }
    }
    let Some(our_session) = session(std::process::id()) else {
        return ("session_unavailable", None);
    };
    // Pin one OS process object. Do not reopen by PID between the image, time and live checks.
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            req.pid,
        )
    };
    if handle.is_null() {
        return ("process_unavailable", None);
    }
    let p = Process(handle);
    if let Err(reason) = running(&p) {
        return (reason, None);
    }
    match session(req.pid) {
        Some(id) if id == our_session => (),
        Some(_) => return ("different_session", None),
        None => return ("session_unavailable", None),
    }
    // Query only executable image metadata. Do not open or canonicalize a caller-supplied path.
    let Some(native) = image(&p, PROCESS_NAME_NATIVE) else {
        return ("image_unavailable", None);
    };
    if !local_volume_image(&native) {
        return ("unverified_volume", None);
    }
    let Some(visible) = image(&p, 0) else {
        return ("image_unavailable", None);
    };
    if visible != req.path {
        return ("path_mismatch", None);
    }
    let (mut created, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    if unsafe { GetProcessTimes(p.0, &mut created, &mut exit, &mut kernel, &mut user) } == 0 {
        return ("instance_unavailable", None);
    }
    let ticks = ((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64;
    let token = format!("{ticks:016x}");
    if req
        .instance_token
        .as_ref()
        .is_some_and(|expected| expected != &token)
    {
        return ("stale_instance", None);
    }
    if let Err(reason) = running(&p) {
        return (reason, None);
    }
    ("observed_exact_image", Some(token))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_paths_and_untrusted_namespace_are_conservative() {
        assert!(ordinary_dos_path(r"C:\Tools\例子 1\App.exe"));
        for bad in [
            r"App.exe",
            r"\dev\App.exe",
            r"\\server\share\App.exe",
            r"\\?\C:\Tools\App.exe",
            r"C:app.exe",
            r"C:\Tools\..\App.exe",
            r"C:\a\\b.exe",
            r"C:\A\x:other",
            "C:\\A\\trailing.",
        ] {
            assert!(!ordinary_dos_path(bad), "{bad}");
        }
        assert!(local_volume_image(
            r"\Device\HarddiskVolume17\Tools\App.exe"
        ));
        for other in [
            r"\Device\Mup\server\share\App.exe",
            r"\Device\HarddiskVolumeX\app.exe",
            "\\Device\\HarddiskVolume42\\",
            r"\Device\HarddiskVolume\Tools\App.exe",
        ] {
            assert!(!local_volume_image(other));
        }
    }

    #[test]
    fn tokens_are_canonical_not_rounded_json_numbers() {
        assert!(valid_token("01dcbb98bf315a01"));
        for t in [
            "",
            "000",
            "01DCBB98BF315A01",
            "01dcbb98bf315a0x",
            "00000000000000000",
        ] {
            assert!(!valid_token(t));
        }
    }
}
