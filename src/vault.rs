//! Desktop catalogs are tied to the current Windows account. No cleartext
//! node credentials travel through the desktop command channel.
use anyhow::Result;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_yaml_ng::Value;

pub fn seal(nodes: &[Value]) -> Result<String> {
    let bytes = serde_json::to_vec(nodes)?;
    Ok(STANDARD.encode(protect(bytes, true)?))
}

pub fn open(token: &str) -> Result<Vec<Value>> {
    let bytes = protect(STANDARD.decode(token)?, false)?;
    serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("节点缓存无效，请刷新订阅"))
}

#[allow(dead_code)]
pub fn seal_text(text: &str) -> Result<String> {
    Ok(STANDARD.encode(protect(text.as_bytes().to_vec(), true)?))
}

#[allow(dead_code)]
pub fn open_text(token: &str) -> Result<String> {
    Ok(String::from_utf8(protect(STANDARD.decode(token)?, false)?)?)
}

#[cfg(not(windows))]
fn protect(_: Vec<u8>, _: bool) -> Result<Vec<u8>> {
    anyhow::bail!("本地加密缓存仅用于 Windows 桌面端")
}

#[cfg(windows)]
fn protect(mut data: Vec<u8>, seal: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len())?,
        pbData: data.as_mut_ptr(),
    };
    let mut result = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: input lives through the call. DPAPI allocates its output with
    // LocalAlloc, which must be released after copying exactly cbData bytes.
    unsafe {
        let ok = if seal {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut result,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut result,
            )
        };
        anyhow::ensure!(
            ok != 0 && !result.pbData.is_null(),
            "无法读写此 Windows 账户的节点缓存，请重新导入"
        );
        let bytes = std::slice::from_raw_parts(result.pbData, result.cbData as usize).to_vec();
        LocalFree(result.pbData.cast());
        Ok(bytes)
    }
}
