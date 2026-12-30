use crate::{profile::Profile, windows};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{blocking::Client, redirect::Policy};
use ring::digest::{Context as Sha256, SHA256};
use serde::Deserialize;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

const REPO: &str = "https://api.github.com/repos/mengwEX/slyne";

struct Artifact<'a> {
    url: &'a str,
    bytes: u64,
    sha: &'a str,
}

const MIHOMO: Artifact = Artifact {
    url: "https://github.com/MetaCubeX/mihomo/releases/download/v1.19.35/mihomo-windows-amd64-compatible-v1.19.35.zip",
    bytes: 22436776,
    sha: "ef7dd4dfd66a3c0f89325b6a69a946ca0962f5419c2e35df70d64647cde5dc6a",
};
const PROXIFYRE: Artifact = Artifact {
    url: "https://github.com/wiresock/proxifyre/releases/download/v2.11.0/ProxiFyre-v2.11.0-x64.zip",
    bytes: 1906765,
    sha: "bfa21ffb13a5bf6af9c304d276988b5df0e31ec6f829c87512c4eb88330c7150",
};
const DRIVER: Artifact = Artifact {
    url: "https://github.com/wiresock/ndisapi/releases/download/v3.6.2/Windows.Packet.Filter.3.6.2.1.x64.msi",
    bytes: 819200,
    sha: "9c388c0b7f189f7fa98720bae2caecf7d64f30910838b80b438ecf8956b8502c",
};

const FILTER_FILES: &[&str] = &[
    "ProxiFyre.exe",
    "ProxiFyre.exe.config",
    "ProxiFyre.Configuration.dll",
    "Newtonsoft.Json.dll",
    "NLog.dll",
    "socksify.dll",
    "Topshelf.dll",
];

pub fn has_filter(exe: &Path) -> bool {
    exe.is_file()
        && exe
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("ProxiFyre.exe"))
        && exe
            .parent()
            .is_some_and(|dir| FILTER_FILES.iter().all(|name| dir.join(name).is_file()))
}

fn client() -> Result<Client> {
    let mut builder = Client::builder()
        .user_agent(concat!("Slyne/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(240))
        .redirect(Policy::custom(|attempt| {
            let u = attempt.url();
            if attempt.previous().len() < 5
                && u.scheme() == "https"
                && u.port().is_none()
                && u.username().is_empty()
                && u.password().is_none()
                && u.host_str()
                    .is_some_and(|h| h == "github.com" || h.ends_with(".githubusercontent.com"))
            {
                attempt.follow()
            } else {
                attempt.error("GitHub 下载地址异常")
            }
        }));
    let proxy = Profile::root(crate::CHANNEL)
        .ok()
        .and_then(|root| crate::session::proxy(&root))
        .or_else(windows::internet_proxy);
    if let Some(uri) = proxy {
        builder = builder.no_proxy().proxy(reqwest::Proxy::https(uri)?);
    }
    Ok(builder.build()?)
}

fn fetch(spec: &Artifact, dest: &Path) -> Result<()> {
    let mut response = client()?
        .get(spec.url)
        .send()
        .context("无法连接 GitHub，请检查网络")?
        .error_for_status()?;
    let mut file = OpenOptions::new().create_new(true).write(true).open(dest)?;
    let mut hash = Sha256::new(&SHA256);
    let mut received = 0u64;
    let mut buffer = [0; 81920];
    loop {
        let n = response.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        received += n as u64;
        ensure!(received <= spec.bytes, "下载文件大小不符");
        hash.update(&buffer[..n]);
        file.write_all(&buffer[..n])?;
    }
    let digest: String = hash
        .finish()
        .as_ref()
        .iter()
        .map(|i| format!("{i:02x}"))
        .collect();
    ensure!(
        received == spec.bytes && digest.eq_ignore_ascii_case(spec.sha),
        "校验值不符，已取消安装"
    );
    file.flush()?;
    Ok(())
}

fn install_portable(
    root: &Path,
    spec: &Artifact,
    directory: &str,
    entries: &[&str],
    exe: &str,
) -> Result<PathBuf> {
    let engines = root.join("engines");
    fs::create_dir_all(&engines)?;
    let stage = tempfile::tempdir_in(&engines)?;
    let archive = stage.path().join("source.zip");
    let target = stage.path().join("payload");
    fs::create_dir(&target)?;
    fetch(spec, &archive)?;
    let status = Command::new(windows::system_bin("tar.exe")?)
        .arg("-xf")
        .arg(&archive)
        .arg("-C")
        .arg(&target)
        .args(entries)
        .creation_flags(0x08000000)
        .status()
        .context("无法打开 Windows 解包工具")?;
    ensure!(status.success(), "组件解包失败");
    ensure!(
        entries.iter().all(|name| target.join(name).is_file()),
        "官方包缺少所需组件"
    );
    if entries.len() == 1 {
        fs::rename(target.join(entries[0]), target.join(exe))?;
    }
    let final_path = engines.join(directory);
    if final_path.exists() {
        // A manually managed or previously damaged directory stays available for recovery.
        let alternate = stage
            .path()
            .file_name()
            .and_then(|n| n.to_str())
            .context("无法读取临时目录名称")?;
        let destination = engines.join(format!("{directory}-{alternate}"));
        fs::rename(target, &destination)?;
        return Ok(destination.join(exe));
    }
    fs::rename(target, &final_path)?;
    Ok(final_path.join(exe))
}

pub fn mihomo(root: &Path) -> Result<PathBuf> {
    install_portable(
        root,
        &MIHOMO,
        "Mihomo-1.19.35",
        &["mihomo-windows-amd64-compatible.exe"],
        "mihomo.exe",
    )
}

pub fn proxifyre(root: &Path) -> Result<PathBuf> {
    install_portable(
        root,
        &PROXIFYRE,
        "ProxiFyre-2.11.0",
        FILTER_FILES,
        "ProxiFyre.exe",
    )
}

pub fn driver() -> Result<u32> {
    let stage = tempfile::tempdir()?;
    let path = stage.path().join("Windows.Packet.Filter.x64.msi");
    fetch(&DRIVER, &path)?;
    windows::run_msi(&path, true)
}

pub fn missing(profile: &Profile) -> Vec<&'static str> {
    let mut out = vec![];
    if !profile.core.is_file() {
        out.push("Mihomo");
    }
    if profile.requires_filter() {
        if !has_filter(&profile.filter) {
            out.push("ProxiFyre");
        }
        if !windows::driver_installed() {
            out.push("Windows Packet Filter");
        }
        if !windows::runtime_installed() {
            out.push("Visual C++ x64");
        }
    }
    out
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    size: u64,
    digest: Option<String>,
    state: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Update {
    pub tag: String,
    asset: Asset,
}

fn version(value: &str) -> Option<[u16; 3]> {
    let parts = value
        .split('.')
        .map(|v| v.parse::<u16>().ok())
        .collect::<Option<Vec<_>>>()?;
    let parsed: [u16; 3] = parts.try_into().ok()?;
    (format!("{}.{}.{}", parsed[0], parsed[1], parsed[2]) == value).then_some(parsed)
}

pub fn latest() -> Result<Option<Update>> {
    let client = client()?;
    let reply = client
        .get(format!("{REPO}/releases/latest"))
        .timeout(Duration::from_secs(9))
        .header("Accept", "application/vnd.github+json")
        .send()
        .and_then(|r| r.error_for_status());
    let mut reply = match reply {
        Ok(reply) => reply,
        Err(_) => client
            .get("https://github.com/mengwEX/slyne/releases/latest/download/slyne-update.json")
            .timeout(Duration::from_secs(12))
            .send()?
            .error_for_status()?,
    };
    let mut body = Vec::new();
    (&mut reply).take(2 * 1024 * 1024).read_to_end(&mut body)?;
    let release: Release = serde_json::from_slice(&body)?;
    ensure!(!release.draft && !release.prerelease, "暂时没有正式版");
    let tag = release.tag_name;
    let offered = tag
        .strip_prefix('v')
        .and_then(version)
        .context("正式版版本格式无效")?;
    if offered <= version(env!("CARGO_PKG_VERSION")).context("当前版本格式无效")? {
        return Ok(None);
    }
    let name = format!("slyne-{}-windows-x64.msi", &tag[1..]);
    let asset = release
        .assets
        .into_iter()
        .find(|a| a.name == name && a.state == "uploaded")
        .context("正式版尚未提供 Windows 安装包")?;
    let sha = asset
        .digest
        .as_deref()
        .and_then(|s| s.strip_prefix("sha256:"));
    ensure!(
        (1..=64 * 1024 * 1024).contains(&asset.size)
            && sha.is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())),
        "正式版缺少有效的安装包校验信息"
    );
    Ok(Some(Update { tag, asset }))
}

pub fn stage_update(root: &Path, update: &Update) -> Result<PathBuf> {
    if let Some(path) = cached_update(root, update) {
        return Ok(path);
    }
    let updates = root.join("Updates");
    fs::create_dir_all(&updates)?;
    let temp = tempfile::tempdir_in(&updates)?;
    let output = temp.path().join(&update.asset.name);
    let url = format!(
        "https://github.com/mengwEX/slyne/releases/download/{}/{}",
        update.tag, update.asset.name
    );
    fetch(
        &Artifact {
            url: &url,
            bytes: update.asset.size,
            sha: update.sha256()?,
        },
        &output,
    )?;
    installer_identity(&output, &update.tag[1..])?;
    let path = updates.join(&update.asset.name);
    fs::rename(output, &path).context("无法保存下载的安装包")?;
    Ok(path)
}

impl Update {
    fn sha256(&self) -> Result<&str> {
        self.asset
            .digest
            .as_deref()
            .and_then(|s| s.strip_prefix("sha256:"))
            .context("缺少安装包校验值")
    }
}

pub fn cached_update(root: &Path, update: &Update) -> Option<PathBuf> {
    let path = root.join("Updates").join(&update.asset.name);
    verify_update(path.clone(), update).ok().map(|_| path)
}

pub struct VerifiedUpdate {
    pub path: PathBuf,
    // Keep read-only sharing through the installer handoff.
    _file: File,
}

pub fn verify_update(path: PathBuf, update: &Update) -> Result<VerifiedUpdate> {
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .context("无法读取下载的安装包")?;
    ensure!(
        file.metadata()?.len() == update.asset.size,
        "安装包大小不符，请重新下载"
    );
    let mut digest = Sha256::new(&SHA256);
    let mut buffer = [0u8; 81920];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    let hash: String = digest
        .finish()
        .as_ref()
        .iter()
        .map(|i| format!("{i:02x}"))
        .collect();
    ensure!(
        hash.eq_ignore_ascii_case(update.sha256()?),
        "安装包校验失败，请重新下载"
    );
    installer_identity(&path, &update.tag[1..])?;
    Ok(VerifiedUpdate { path, _file: file })
}

#[link(name = "msi")]
unsafe extern "system" {
    fn MsiOpenDatabaseW(path: *const u16, mode: *const u16, database: *mut u32) -> u32;
    fn MsiDatabaseOpenViewW(database: u32, sql: *const u16, view: *mut u32) -> u32;
    fn MsiViewExecute(view: u32, record: u32) -> u32;
    fn MsiViewFetch(view: u32, record: *mut u32) -> u32;
    fn MsiRecordGetStringW(record: u32, field: u32, text: *mut u16, len: *mut u32) -> u32;
    fn MsiCloseHandle(handle: u32) -> u32;
}

struct MsiHandle(u32);
impl Drop for MsiHandle {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe { MsiCloseHandle(self.0) };
        }
    }
}

fn installer_identity(path: &Path, version: &str) -> Result<()> {
    let file = File::open(path)?;
    let mut db = MsiHandle(0);
    let name = windows::wide(path);
    ensure!(
        unsafe { MsiOpenDatabaseW(name.as_ptr(), std::ptr::null(), &mut db.0) } == 0,
        "无法读取 MSI"
    );
    for (key, expected) in [
        ("ProductName", "Slyne"),
        ("ProductVersion", version),
        ("UpgradeCode", "{BAA7BA5B-8E28-4F8B-89E4-CC9293212F0F}"),
    ] {
        let query = windows::wide(format!(
            "SELECT \u{0060}Value\u{0060} FROM \u{0060}Property\u{0060} WHERE \u{0060}Property\u{0060} = '{key}'"
        ));
        let (mut view, mut record) = (MsiHandle(0), MsiHandle(0));
        let mut buffer = [0u16; 128];
        let mut len = buffer.len() as u32;
        let ok = unsafe {
            MsiDatabaseOpenViewW(db.0, query.as_ptr(), &mut view.0) == 0
                && MsiViewExecute(view.0, 0) == 0
                && MsiViewFetch(view.0, &mut record.0) == 0
                && MsiRecordGetStringW(record.0, 1, buffer.as_mut_ptr(), &mut len) == 0
        };
        if !ok
            || !String::from_utf16_lossy(&buffer[..(len as usize).min(buffer.len())])
                .eq_ignore_ascii_case(expected)
        {
            bail!("安装包的产品标识或版本不符");
        }
    }
    drop(file);
    Ok(())
}
