//! Offline publisher's tool. Built explicitly as a Cargo example; never included in an MSI.
#[cfg(windows)]
mod preview_msi;

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use relay_rs::preview_manifest::{MAX_META, decode_hex, signed_envelope};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Parser)]
#[command(about = "Prepare or seal an offline Slyne Windows Preview update document")]
struct Args {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Inspect a known, final MSI read-only and create the exact bytes for the offline signer.
    Prepare {
        #[arg(long)]
        msi: PathBuf,
        /// SHA-256 from an independent trusted package/build receipt, after any platform signing.
        #[arg(long)]
        expected_sha256: String,
        /// Require the MSI's product version to be newer than this published preview version.
        #[arg(long)]
        after: String,
        /// New, local absolute path for the unsigned document bytes. Never overwritten.
        #[arg(long)]
        out: PathBuf,
    },
    /// Verify and package a detached signer result. No private key is loaded by this operation.
    Seal {
        #[arg(long)]
        document: PathBuf,
        /// Path to the signer's raw, exactly 64-byte Ed25519 signature, not a hex file.
        #[arg(long)]
        signature: PathBuf,
        /// Pinned, raw 32-byte Ed25519 public key encoded as 64 hex digits.
        #[arg(long)]
        public_key: String,
        /// New local absolute path for the envelope. Never overwritten.
        #[arg(long)]
        out: PathBuf,
    },
}

fn check_existing(path: &Path) -> Result<()> {
    ensure!(path.is_absolute(), "local absolute path required");
    #[cfg(windows)]
    preview_msi::check_fixed_path(path)?;
    Ok(())
}

fn output_parent(path: &Path) -> Result<&Path> {
    ensure!(
        path.is_absolute() && path.file_name().is_some(),
        "absolute output filename required"
    );
    let parent = path.parent().context("invalid output path")?;
    check_existing(parent)?;
    ensure!(parent.is_dir(), "output directory must already exist");
    // On Windows also reject ADS or alternate encodings of a file component.
    #[cfg(windows)]
    preview_msi::check_filename(path.file_name().context("invalid output path")?)?;
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Ok(_) => anyhow::bail!("output_already_exists"),
        Err(_) => anyhow::bail!("cannot_access_output"),
    }
    Ok(parent)
}

fn limited_file(path: &Path, max: u64) -> Result<Vec<u8>> {
    check_existing(path)?;
    let file = File::open(path).context("cannot_read_input")?;
    let meta = file.metadata().context("cannot_read_input")?;
    ensure!(meta.is_file() && meta.len() <= max, "invalid_input_size");
    let mut data = Vec::new();
    file.take(max + 1)
        .read_to_end(&mut data)
        .context("cannot_read_input")?;
    ensure!(data.len() as u64 <= max, "invalid_input_size");
    Ok(data)
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = output_parent(path)?;
    let mut output = tempfile::NamedTempFile::new_in(parent).context("cannot_create_output")?;
    output.write_all(bytes).context("cannot_write_output")?;
    output.as_file().sync_all().context("cannot_write_output")?;
    output
        .persist_noclobber(path)
        .context("cannot_publish_without_overwriting")?;
    Ok(())
}

fn prepare(msi: &Path, expected_sha256: &str, after: &str, out: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use relay_rs::preview_manifest::Version;
        let expected = decode_hex::<32>(expected_sha256).context("invalid_expected_sha256")?;
        let published = Version::parse(after).context("invalid_previous_version")?;
        let dir = output_parent(out)?;
        let document = preview_msi::verified_document(msi, &expected, published, dir)?;
        write_new(out, &document)
    }
    #[cfg(not(windows))]
    {
        let _ = (msi, expected_sha256, after, out);
        anyhow::bail!("msi_preparation_requires_windows")
    }
}

fn run(action: Action) -> Result<()> {
    match action {
        Action::Prepare {
            msi,
            expected_sha256,
            after,
            out,
        } => prepare(&msi, &expected_sha256, &after, &out),
        Action::Seal {
            document,
            signature,
            public_key,
            out,
        } => {
            let _ = output_parent(&out)?;
            let key = decode_hex::<32>(&public_key).context("invalid_update_public_key")?;
            let sig: [u8; 64] = limited_file(&signature, 64)?
                .try_into()
                .map_err(|_| anyhow::anyhow!("invalid_update_signature_length"))?;
            let document = limited_file(&document, MAX_META)?;
            let envelope = signed_envelope(&document, &sig, &key)?;
            write_new(&out, &envelope)
        }
    }
}

fn main() -> Result<()> {
    run(Args::parse().command)
}
