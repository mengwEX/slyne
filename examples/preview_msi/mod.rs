//! Only read-only database APIs. They do not open an install session or run package actions.
use anyhow::{Context, Result, bail, ensure};
use relay_rs::preview_manifest::{
    MAX_INSTALLER, UPGRADE_CODE, Version, installer_name, unsigned_document,
};
use ring::digest;
use std::{
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::{Component, Path, PathBuf, Prefix},
    ptr,
};
use windows_sys::Win32::{
    Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, FILETIME},
    Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW},
    System::ApplicationInstallationAndServicing::{
        MSIHANDLE, MsiCloseHandle, MsiDatabaseOpenViewW, MsiGetSummaryInformationW,
        MsiOpenDatabaseW, MsiRecordGetStringW, MsiSummaryInfoGetPropertyW, MsiViewExecute,
        MsiViewFetch,
    },
};

// Windows SDK constants used only for metadata reads.
const DRIVE_FIXED: u32 = 3;
const PID_TEMPLATE: u32 = 7;
const VT_LPSTR: u32 = 30;
const STRING_CAP: usize = 512;

pub(super) fn check_filename(name: &OsStr) -> Result<()> {
    ensure!(
        name.to_str().is_some_and(|s| {
            !s.is_empty()
                && !s.ends_with(['.', ' '])
                && !s.chars().any(|ch| {
                    ch.is_control() || matches!(ch, ':' | '*' | '?' | '<' | '>' | '|' | '"')
                })
        }),
        "ordinary_windows_filename_required"
    );
    Ok(())
}

pub(super) fn check_fixed_path(path: &Path) -> Result<()> {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        bail!("local_drive_path_required")
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        bail!("local_drive_path_required")
    };
    ensure!(
        matches!(parts.next(), Some(Component::RootDir)),
        "local_drive_path_required"
    );
    let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    ensure!(
        unsafe { GetDriveTypeW(root.as_ptr()) } == DRIVE_FIXED,
        "fixed_local_drive_required"
    );
    // Inspect components from the root downward, refusing mapped/reparse paths before open.
    // This is a publisher-owned build directory, not a security boundary against a local writer.
    let mut current = PathBuf::from(format!("{}:\\", char::from(letter)));
    for component in parts {
        let Component::Normal(name) = component else {
            bail!("local_drive_path_required")
        };
        check_filename(name)?;
        current.push(name);
        let info = fs::symlink_metadata(&current).context("cannot_read_local_path")?;
        ensure!(
            info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "reparse_points_not_allowed"
        );
    }
    Ok(())
}

struct Handle(MSIHANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // Every handle owns a read-only database/view/record or summary handle.
        unsafe {
            MsiCloseHandle(self.0);
        }
    }
}

fn status(code: u32, operation: &'static str) -> Result<()> {
    ensure!(code == ERROR_SUCCESS, "{operation} ({code})");
    Ok(())
}

fn utf16(value: &OsStr) -> Result<Vec<u16>> {
    let mut wide = value.encode_wide().collect::<Vec<_>>();
    ensure!(!wide.contains(&0), "invalid_database_path");
    wide.push(0);
    Ok(wide)
}

fn open_database(path: &Path) -> Result<Handle> {
    let path = utf16(path.as_os_str())?;
    let mut raw = 0;
    // MSIDBOPEN_READONLY is a null pointer, not a write mode or an install session.
    status(
        unsafe { MsiOpenDatabaseW(path.as_ptr(), ptr::null(), &mut raw) },
        "msi_database_unreadable",
    )?;
    Ok(Handle(raw))
}

fn get_view(database: &Handle, sql: &str) -> Result<Handle> {
    let sql = utf16(OsStr::new(sql))?;
    let mut raw_view = 0;
    status(
        unsafe { MsiDatabaseOpenViewW(database.0, sql.as_ptr(), &mut raw_view) },
        "msi_expected_table_missing",
    )?;
    let view = Handle(raw_view);
    status(
        unsafe { MsiViewExecute(view.0, 0) },
        "msi_read_query_failed",
    )?;
    Ok(view)
}

fn fetch(view: &Handle) -> Result<Option<String>> {
    let mut raw_record = 0;
    let code = unsafe { MsiViewFetch(view.0, &mut raw_record) };
    if code == ERROR_NO_MORE_ITEMS {
        return Ok(None);
    }
    status(code, "msi_read_query_failed")?;
    let record = Handle(raw_record);
    let mut value = [0_u16; STRING_CAP];
    let mut n = value.len() as u32;
    status(
        unsafe { MsiRecordGetStringW(record.0, 1, value.as_mut_ptr(), &mut n) },
        "msi_invalid_metadata",
    )?;
    Ok(Some(from_buffer(&value, n)?))
}

fn from_buffer(value: &[u16], n: u32) -> Result<String> {
    let text = value.get(..n as usize).context("msi_invalid_metadata")?;
    ensure!(!text.contains(&0), "msi_invalid_metadata");
    String::from_utf16(text).context("msi_invalid_metadata")
}

fn single(database: &Handle, sql: &str) -> Result<Option<String>> {
    let view = get_view(database, sql)?;
    let out = fetch(&view)?;
    if out.is_some() {
        ensure!(fetch(&view)?.is_none(), "duplicate_msi_metadata");
    }
    Ok(out)
}

fn template(database: &Handle) -> Result<String> {
    let mut raw = 0;
    status(
        unsafe { MsiGetSummaryInformationW(database.0, ptr::null(), 0, &mut raw) },
        "msi_summary_unreadable",
    )?;
    let summary = Handle(raw);
    let (mut kind, mut integer, mut date) = (0, 0, FILETIME::default());
    let mut value = [0_u16; STRING_CAP];
    let mut n = value.len() as u32;
    status(
        unsafe {
            MsiSummaryInfoGetPropertyW(
                summary.0,
                PID_TEMPLATE,
                &mut kind,
                &mut integer,
                &mut date,
                value.as_mut_ptr(),
                &mut n,
            )
        },
        "msi_template_unreadable",
    )?;
    ensure!(kind == VT_LPSTR, "msi_invalid_template");
    from_buffer(&value, n)
}

fn name_matches(field: Option<String>, expected: &str) -> bool {
    field
        .as_deref()
        .is_some_and(|s| s.rsplit('|').next() == Some(expected))
}

fn inspect_database(path: &Path) -> Result<Version> {
    let db = open_database(path)?;
    // Static, read-only SQL. The input path and update fields are never used as SQL.
    let code = single(
        &db,
        "SELECT `Value` FROM `Property` WHERE `Property` = 'UpgradeCode'",
    )?
    .context("wrong_preview_upgrade_code")?;
    let guid = code.strip_prefix('{').and_then(|s| s.strip_suffix('}'));
    ensure!(
        guid.is_some_and(|s| s.eq_ignore_ascii_case(UPGRADE_CODE)),
        "wrong_preview_upgrade_code"
    );
    let target = template(&db)?;
    ensure!(
        target
            .split_once(';')
            .is_some_and(|(platform, lang)| platform == "x64"
                && (lang.is_empty()
                    || (lang.bytes().all(|b| b.is_ascii_digit()) && lang.parse::<u16>().is_ok()))),
        "wrong_msi_architecture"
    );
    let product = single(
        &db,
        "SELECT `Value` FROM `Property` WHERE `Property` = 'ProductName'",
    )?;
    ensure!(
        product.as_deref() == Some("Slyne Preview"),
        "wrong_preview_product_name"
    );
    let all_users = single(
        &db,
        "SELECT `Value` FROM `Property` WHERE `Property` = 'ALLUSERS'",
    )?;
    ensure!(
        all_users.as_deref().is_none_or(str::is_empty),
        "wrong_msi_install_scope"
    );

    let cli = single(
        &db,
        "SELECT `FileName` FROM `File` WHERE `File` = 'RelayExe'",
    )?;
    let desktop = single(
        &db,
        "SELECT `FileName` FROM `File` WHERE `File` = 'DesktopExe'",
    )?;
    ensure!(
        name_matches(cli, "relay-rs.exe") && name_matches(desktop, "relay-rs-desktop.exe"),
        "expected_preview_payload_missing"
    );
    let media = get_view(&db, "SELECT `Cabinet` FROM `Media`")?;
    let mut cabinets = 0;
    while let Some(cab) = fetch(&media)? {
        ensure!(
            cab.strip_prefix('#')
                .is_some_and(|s| !s.is_empty() && !s.contains(['\\', '/', ':'])),
            "external_msi_media_not_allowed"
        );
        cabinets += 1;
        ensure!(cabinets <= 256, "msi_media_limit");
    }
    ensure!(cabinets > 0, "embedded_msi_media_required");
    let raw = single(
        &db,
        "SELECT `Value` FROM `Property` WHERE `Property` = 'ProductVersion'",
    )?
    .context("invalid_msi_product_version")?;
    Version::parse(&raw).context("invalid_msi_product_version")
}

pub(super) fn verified_document(
    msi: &Path,
    expected: &[u8; 32],
    after: Version,
    output_dir: &Path,
) -> Result<Vec<u8>> {
    check_fixed_path(msi)?;
    let name = msi
        .file_name()
        .and_then(OsStr::to_str)
        .context("invalid_installer_filename")?;
    ensure!(name.ends_with(".msi"), "invalid_installer_filename");
    let mut input = File::open(msi).context("installer_read_failed")?;
    let meta = input.metadata().context("installer_read_failed")?;
    ensure!(
        meta.is_file() && (1..=MAX_INSTALLER).contains(&meta.len()),
        "invalid_installer_size"
    );

    // Inspect only a private snapshot of the bytes that satisfied the independent digest.
    // The source MSI is never changed, and a concurrent source rewrite cannot change this snapshot.
    let scratch = tempfile::Builder::new()
        .prefix(".slyne-msi-")
        .tempdir_in(output_dir)?;
    let snapshot = scratch.path().join("candidate.msi");
    let mut copy = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&snapshot)?;
    let mut hasher = digest::Context::new(&digest::SHA256);
    let mut buffer = [0_u8; 64 * 1024];
    let mut length = 0;
    loop {
        let n = input.read(&mut buffer).context("installer_read_failed")?;
        if n == 0 {
            break;
        }
        length += n as u64;
        ensure!(length <= MAX_INSTALLER, "invalid_installer_size");
        hasher.update(&buffer[..n]);
        copy.write_all(&buffer[..n])?;
    }
    ensure!(length == meta.len(), "installer_size_mismatch");
    ensure!(
        hasher.finish().as_ref() == expected,
        "installer_hash_mismatch"
    );
    copy.sync_all()?;
    drop(copy);
    let version = inspect_database(&snapshot)?;
    ensure!(version > after, "installer_is_not_a_newer_version");
    ensure!(
        name == installer_name(version),
        "invalid_installer_filename"
    );
    unsigned_document(version, name, length, expected)
}
