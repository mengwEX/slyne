//! Read-only Debian package identity checks. No package-manager write/install operations.
use super::update::Version;
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashSet,
    ffi::OsStr,
    fs,
    io::Read,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::Path,
    process::{Command, Stdio},
};

const QUERY: &str = "/usr/bin/dpkg-query";
const DEB: &str = "/usr/bin/dpkg-deb";
const PACKAGE: &str = "relay-rs:amd64";
const HOME: &str = "https://github.com/mengwEX/slyne";
const PAYLOAD: [&str; 4] = [
    "/usr/bin/relay-rs",
    "/usr/bin/relay-rs-desktop",
    "/usr/share/applications/io.github.mengwex.relay-rs.desktop",
    "/usr/share/icons/hicolor/scalable/apps/io.github.mengwex.relay-rs.svg",
];

// Package names alone cannot distinguish the CLI-only and desktop flavors, which use the
// same dpkg identity. Use absolute distro tools; never execute the selected file or its hooks.
fn output(tool: &str, args: &[&OsStr]) -> Result<String> {
    const LIMIT: u64 = 64 * 1024;
    let mut child = Command::new(tool)
        .args(args)
        .env_clear()
        .env("LC_ALL", "C")
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("debian_inspection_failed")?;
    let mut buf = Vec::new();
    let read = child
        .stdout
        .take()
        .context("debian_inspection_failed")?
        .take(LIMIT + 1)
        .read_to_end(&mut buf);
    if read.is_err() || buf.len() as u64 > LIMIT {
        let _ = child.kill();
        let _ = child.wait();
        bail!("debian_inspection_failed");
    }
    ensure!(
        child.wait().context("debian_inspection_failed")?.success(),
        "debian_inspection_failed"
    );
    String::from_utf8(buf).map_err(|_| anyhow::anyhow!("debian_inspection_failed"))
}

pub(super) fn installed() -> Option<Version> {
    let fmt = "-f=${Status}|${Package}|${Architecture}|${Version}|${Homepage}";
    let fields = output(QUERY, &["-W".as_ref(), fmt.as_ref(), PACKAGE.as_ref()]).ok()?;
    let f: Vec<_> = fields.split('|').collect();
    if f.len() != 5
        || f[0] != "install ok installed"
        || f[1] != "relay-rs"
        || f[2] != "amd64"
        || f[4] != HOME
    {
        return None;
    }
    let version = Version::parse(f[3])?;
    let listing = output(QUERY, &["-L".as_ref(), PACKAGE.as_ref()]).ok()?;
    let names: HashSet<_> = listing.lines().collect();
    PAYLOAD
        .iter()
        .all(|p| names.contains(*p) && fs::symlink_metadata(p).is_ok_and(|info| info.is_file()))
        .then_some(version)
}

pub(super) fn inspect(path: &Path, version: Version) -> Result<()> {
    let fmt = "--showformat=${Package}|${Version}|${Architecture}|${Homepage}";
    let fields = output(DEB, &[fmt.as_ref(), "--show".as_ref(), path.as_os_str()])?;
    ensure!(
        fields == format!("relay-rs|{version}|amd64|{HOME}"),
        "wrong_debian_package"
    );
    let listing = output(DEB, &["--contents".as_ref(), path.as_os_str()])?;
    // dpkg-deb --contents under LC_ALL=C: permissions, uid/gid, size, date, time, path.
    let files: HashSet<_> = listing
        .lines()
        .filter_map(|line| {
            let f: Vec<_> = line.split_ascii_whitespace().collect();
            (f.len() == 6 && f[0].starts_with('-'))
                .then(|| f[5].strip_prefix('.'))
                .flatten()
        })
        .collect();
    ensure!(
        PAYLOAD.iter().all(|p| files.contains(*p)),
        "not_a_debian_desktop_package"
    );
    Ok(())
}

pub(super) fn private_cache(cache: &Path) -> Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(cache) {
        Ok(()) => (),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
        Err(_) => bail!("installer_stage_failed"),
    }
    let info = fs::symlink_metadata(cache).context("installer_stage_failed")?;
    // The trust file is already in the caller's config directory. Refuse an inherited public
    // directory or symlink for the cache; never chmod, replace or repair someone else's path.
    let user = fs::metadata("/proc/self")
        .context("installer_stage_failed")?
        .uid();
    ensure!(
        info.is_dir() && info.uid() == user && info.mode() & 0o077 == 0,
        "insecure_update_cache"
    );
    Ok(())
}
