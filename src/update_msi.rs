//! Read-only Windows Installer database inspection; no installer or custom action is invoked.
use anyhow::Result;

#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) fn inspect(path: &std::path::Path, version: &str, family: &str) -> Result<()> {
    use anyhow::{Context, ensure};
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt, ptr};

    #[link(name = "msi")]
    unsafe extern "system" {
        fn MsiOpenDatabaseW(path: *const u16, persistence: *const u16, out: *mut u32) -> u32;
        fn MsiDatabaseOpenViewW(db: u32, sql: *const u16, out: *mut u32) -> u32;
        fn MsiViewExecute(view: u32, params: u32) -> u32;
        fn MsiViewFetch(view: u32, out: *mut u32) -> u32;
        fn MsiRecordGetStringW(rec: u32, field: u32, buf: *mut u16, chars: *mut u32) -> u32;
        fn MsiGetSummaryInformationW(db: u32, path: *const u16, updates: u32, out: *mut u32) -> u32;
        fn MsiSummaryInfoGetPropertyW(
            info: u32, property: u32, kind: *mut u32, integer: *mut i32, time: *mut std::ffi::c_void,
            buf: *mut u16, chars: *mut u32,
        ) -> u32;
        fn MsiCloseHandle(handle: u32) -> u32;
    }

    struct Handle(u32);
    impl Drop for Handle {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe { MsiCloseHandle(self.0); }
            }
        }
    }
    fn wide(s: &OsStr) -> Vec<u16> { s.encode_wide().chain([0]).collect() }
    fn checked(rc: u32) -> Result<()> {
        ensure!(rc == 0, "installer_database_unreadable");
        Ok(())
    }
    fn value(db: u32, field: &'static str) -> Result<Option<String>> {
        // All queried column/property names are compile-time constants below.
        let sql = format!("SELECT \u{60}Value\u{60} FROM \u{60}Property\u{60} WHERE \u{60}Property\u{60}='{field}'");
        let sql = wide(OsStr::new(&sql));
        let mut view = Handle(0);
        let mut record = Handle(0);
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        unsafe {
            checked(MsiDatabaseOpenViewW(db, sql.as_ptr(), &mut view.0))?;
            checked(MsiViewExecute(view.0, 0))?;
            let result = MsiViewFetch(view.0, &mut record.0);
            if result == 259 { return Ok(None); } // ERROR_NO_MORE_ITEMS
            checked(result)?;
            checked(MsiRecordGetStringW(record.0, 1, buf.as_mut_ptr(), &mut len))?;
        }
        Ok(Some(String::from_utf16(&buf[..len as usize]).context("installer_identity_mismatch")?))
    }

    let path = wide(path.as_os_str());
    let mut db = Handle(0);
    let mut info = Handle(0);
    let mut kind = 0u32;
    let mut tpl = [0u16; 128];
    let mut len = tpl.len() as u32;
    unsafe {
        checked(MsiOpenDatabaseW(path.as_ptr(), ptr::null(), &mut db.0))?; // MSIDBOPEN_READONLY
        checked(MsiGetSummaryInformationW(db.0, ptr::null(), 0, &mut info.0))?;
        checked(MsiSummaryInfoGetPropertyW(
            info.0, 7, &mut kind, ptr::null_mut(), ptr::null_mut(), tpl.as_mut_ptr(), &mut len,
        ))?; // PID_TEMPLATE, VT_LPSTR
    }
    let template = String::from_utf16_lossy(&tpl[..len as usize]);
    let all_users = value(db.0, "ALLUSERS")?;
    let per_user = match all_users.as_deref() {
        None | Some("") => true,
        Some("2") => value(db.0, "MSIINSTALLPERUSER")?.as_deref() == Some("1"),
        _ => false,
    };
    ensure!(
        per_user && kind == 30
            && template.split(';').next().is_some_and(|v| v.eq_ignore_ascii_case("x64"))
            && value(db.0, "ProductName")?.as_deref() == Some("Slyne Preview")
            && value(db.0, "ProductVersion")?.as_deref() == Some(version)
            && value(db.0, "UpgradeCode")?.is_some_and(|v| v.eq_ignore_ascii_case(&format!("{{{family}}}"))),
        "installer_identity_mismatch"
    );
    Ok(())
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
pub(super) fn inspect(_path: &std::path::Path, _version: &str, _family: &str) -> Result<()> {
    anyhow::bail!("unsupported_install")
}
