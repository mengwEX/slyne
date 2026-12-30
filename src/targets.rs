use anyhow::Result;

/// Use the same key before and after a Store update, even if the old
/// directory is already gone. Different entry points remain distinct.
#[cfg(windows)]
pub fn identity(path: &str) -> String {
    if let Some((family, relative)) = packages::entry(path) {
        let len = family.iter().position(|&c| c == 0).unwrap_or(family.len());
        format!(
            "appx:{}\\{}",
            String::from_utf16_lossy(&family[..len]),
            relative.display()
        )
        .to_lowercase()
    } else {
        path.replace('/', "\\").to_lowercase()
    }
}

pub fn resolve(path: &str) -> Result<Vec<String>> {
    #[cfg(windows)]
    if let Some((family, relative)) = packages::entry(path) {
        return packages::installed_paths(&family, &relative);
    }
    Ok(vec![path.to_owned()])
}

#[cfg(windows)]
mod packages {
    use anyhow::{Result, bail, ensure};
    use std::{
        ffi::{OsStr, OsString},
        os::windows::ffi::{OsStrExt, OsStringExt},
        path::{Component, Path, PathBuf},
        ptr::null_mut,
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS},
        Storage::Packaging::Appx::{
            GetPackagePathByFullName, GetPackagesByPackageFamily, PackageFamilyNameFromFullName,
        },
    };

    fn wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(Some(0)).collect()
    }

    fn family(full_name: &OsStr) -> Option<Vec<u16>> {
        let full_name = wide(full_name);
        let mut buffer = vec![0; 256];
        let mut len = buffer.len() as u32;
        // SAFETY: the supplied buffers are valid up to the given lengths.
        let result = unsafe {
            PackageFamilyNameFromFullName(full_name.as_ptr(), &mut len, buffer.as_mut_ptr())
        };
        (result == ERROR_SUCCESS).then_some(buffer)
    }

    fn path(full_name: *const u16) -> Option<PathBuf> {
        let mut len = 0;
        // SAFETY: the package name comes from GetPackagesByPackageFamily.
        if unsafe { GetPackagePathByFullName(full_name, &mut len, null_mut()) }
            != ERROR_INSUFFICIENT_BUFFER
            || len == 0
            || len > 32768
        {
            return None;
        }
        let mut buffer = vec![0; len as usize];
        if unsafe { GetPackagePathByFullName(full_name, &mut len, buffer.as_mut_ptr()) }
            != ERROR_SUCCESS
        {
            return None;
        }
        let len = buffer.iter().position(|&ch| ch == 0)?;
        Some(OsString::from_wide(&buffer[..len]).into())
    }

    pub fn entry(configured: &str) -> Option<(Vec<u16>, PathBuf)> {
        let normalized = configured.replace('/', "\\");
        let mut components = Path::new(&normalized).components();
        while let Some(part) = components.next() {
            if part.as_os_str().eq_ignore_ascii_case("WindowsApps") {
                let Component::Normal(full_name) = components.next()? else {
                    return None;
                };
                let family = family(full_name)?;
                let remaining: Vec<_> = components.collect();
                if remaining.is_empty()
                    || remaining.iter().any(|c| !matches!(c, Component::Normal(_)))
                {
                    return None;
                }
                let relative: PathBuf = remaining.iter().map(|part| part.as_os_str()).collect();
                return Some((family, relative));
            }
        }
        None
    }

    pub fn installed_paths(family: &[u16], relative: &Path) -> Result<Vec<String>> {
        let (mut count, mut chars) = (0, 0);
        // SAFETY: this first call only queries buffer sizes.
        let result = unsafe {
            GetPackagesByPackageFamily(
                family.as_ptr(),
                &mut count,
                null_mut(),
                &mut chars,
                null_mut(),
            )
        };
        if count == 0 {
            bail!("应用所属的 Windows 软件包未注册到当前账户，请重新选择应用");
        }
        ensure!(
            result == ERROR_INSUFFICIENT_BUFFER && count <= 128 && chars <= 65536,
            "无法读取应用包"
        );
        let mut names = vec![null_mut(); count as usize];
        let mut buffer = vec![0u16; chars as usize];
        // SAFETY: name pointers are backed by buffer for the duration of this function.
        let result = unsafe {
            GetPackagesByPackageFamily(
                family.as_ptr(),
                &mut count,
                names.as_mut_ptr(),
                &mut chars,
                buffer.as_mut_ptr(),
            )
        };
        ensure!(
            result == ERROR_SUCCESS,
            "无法读取已安装的应用版本，请稍后重试"
        );
        let mut paths: Vec<String> = names
            .into_iter()
            .take(count as usize)
            .filter(|name| !name.is_null())
            .filter_map(|name| path(name))
            .map(|install| install.join(relative))
            .filter(|exe| exe.is_file())
            .filter_map(|exe| exe.into_os_string().into_string().ok())
            .collect();
        paths.sort_by_key(|path| path.to_lowercase());
        paths.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        ensure!(
            !paths.is_empty(),
            "应用升级后入口文件已变化，请重新选择应用"
        );
        Ok(paths)
    }
}
