# Preview updates

Windows x64 Preview can check a locally configured, Ed25519-signed manifest and
verify a manually downloaded installer. The app does not contact GitHub by
default, download installers, run them, embed tokens or bypass platform trust.
The installed Debian amd64 desktop package is also supported (see below). macOS and non-DEB installs have no verified staging path.
Do not use this channel with the standalone CLI installer.

## Private feed, no embedded authentication

Create `update.toml` alongside the **preview** config in
`%LOCALAPPDATA%\RelayRSPreview` (or alongside explicit `--config`). It is absent by
default and the Check button then makes no network request.

```toml
manifest = 'C:\Users\you\Downloads\relay-preview-signed.json'
publisher_public_key = '<64 hexadecimal digits pinned via trusted channel>'
```

The manifest can also be a directly reachable, explicit HTTPS URL without
credentials, query or fragment; it does not follow redirects and the signed
document is mandatory even for local files. For private releases, retrieve
the manifest and installer through your normal authenticated channel. Keep
the manifest's signing key offline and confirm the public key out of band
before configuring it. Never read the public key from the untrusted feed.

## Signed data and staging

The envelope is a JSON object with two fields: `document` (UTF-8 string containing
the exact JSON below) and `signature` (128 hex chars, Ed25519 signature over those
exact UTF-8 bytes). Example illustrative document, not a trusted update:

```json
{"schema":1,"channel":"preview","target":"windows-x64-msi","upgrade_code":"c68b50af-07d5-4cc9-938f-372def61e483","version":"0.2.3","installer_name":"relay-rs-0.2.3-windows-x64-desktop-preview.msi","installer_sha256":"<sha256 in hex>","installer_size":123456}
```

Use a scoped key for the preview channel; only sign verified package bytes
published from the intended protected release pipeline. Windows signing
and operating-system permissions remain separate from this manifest.
The app checks numeric MSI product versions and only stages newer ones.
Verify Installer reads the local package, checks its signed identity,
size and digest while copying, writes a user-local no-clobber file under
`verified-updates`, and reports the path. It does not launch anything.
Apply a staged update through the standard OS installer only after closing
the app, reviewing the release and preserving your normal signing requirements.
Already-present files are independently checked and not overwritten. The
MSI uses the existing Preview UpgradeCode; it neither migrates nor writes
the preview or standalone settings.

CLI: `relay-rs desktop update-check` and `relay-rs desktop update-stage`
(the latter reads JSON `{"path":"..." }` from stdin). Both support the common
`--config` option and return one JSON response. A result from
`update-check` is not authorization to install. Verification rejects
tampered packages, unknown package identity and equal or older versions.

## Publisher notes

Generate a separate Ed25519 keypair in a secure environment, never in
this repository or on a CI runner. Keep the private key offline. To sign
the exact document bytes with OpenSSL 3, run
`openssl pkeyutl -sign -rawin -inkey /secure/preview-ed25519.pem -in document.json -out signature.bin`.
Put the hexadecimal bytes from `signature.bin` and the original UTF-8
document text into the envelope. Do not parse and reserialize the
document after signing. Share a securely confirmed raw 32-byte public
key in hex over a separate channel; do not send the private key. GitHub
repository access alone does not establish the update signing key.

The Windows packaging CI also signs and stages a genuine next-version WiX MSI offline using a throwaway test key and the installed Preview companion, verifies exact bytes, and refuses tampering. It never executes the staged candidate and does not distribute the test key as update trust.

## Linux: Debian amd64 desktop

Use the existing Settings → Updates or agent CLI: `relay-rs desktop update-check`.
To inspect and privately stage a manually obtained DEB, pass its local absolute path:
`printf '%s\n' '{"path":"/home/me/Downloads/slyne.deb"}' | relay-rs desktop update-stage`.
Both operations return JSON; neither downloads or installs the DEB. The CLI reports
the version installed by dpkg, **not** a version supplied on the command line.
No confirmation to publish or install is implied by a successful check.

Set the same `manifest` and independently verified `publisher_public_key` fields
in `update.toml` next to the desktop configuration (normally
`$XDG_CONFIG_HOME/relay-rs` or `~/.config/relay-rs`). Without this file, no
request is sent. No public update feed or distributor key is configured by default.

Linux requires its own signed payload, not an MSI document. Example only:
```json
{"schema":2,"channel":"preview","target":"linux-amd64-desktop-deb","debian_package":"relay-rs","version":"0.2.3","installer_name":"relay-rs-0.2.3-linux-amd64-desktop-preview.deb","installer_size":123456,"installer_sha256":"<64 hex digits>"}
```

The source DEB can be renamed in Downloads; the staged name is always the exact
signed canonical name. Version is a canonical upstream X.Y.Z only; distribution
rebuilds, epochs, suffixes and other architectures are intentionally not offered.
The desktop and standalone CLI historically share the Debian package name. Both
the installed dpkg record **and** its registered, present CLI, GUI, menu entry
and icon must identify the desktop package, otherwise the command reports
`unsupported_install` before reading the feed. Held/partially installed packages
aren't offered an update. The newer DEB's authenticated bytes are independently
inspected for package name, version, architecture, project homepage and desktop
payload; a valid signature covering the wrong package does not make it a desktop
update. The cache is private (0700 directory, 0600 file), symlinks are not accepted,
and existing files are verified, never replaced. A staged DEB is not a successful
package installation, an apt repository, a signature by the OS distributor or
permission to run package scripts. Operating-system trust and installation stay
with the user. A full replacement of the desktop with the CLI outside Slyne is
not prevented by the updater.

### Reproducing the Debian acceptance check

In a disposable, offline Ubuntu amd64 environment that already has the older desktop
package installed, build the companion from this branch. Provide the separately
obtained newer desktop DEB, its independently approved SHA-256, and the installed
and candidate versions to the ignored integration test:

```sh
SLYNE_ACCEPT_INSTALLED_VERSION=0.2.2 SLYNE_ACCEPT_DEB_VERSION=0.2.3 \
SLYNE_ACCEPT_DEB=/absolute/path/to/the/candidate.deb \
SLYNE_ACCEPT_DEB_SHA256='replace-with-approved-64-hex-digit-hash' \
cargo test --locked --offline --test desktop_deb_update -- --ignored --nocapture
```

Replace the hash placeholder before running. The test makes a fresh ephemeral test
key in memory and never writes its private key or configures trust outside its
temporary directory. It checks the actual signed file through the accompanying CLI;
it does **not** sign/release the package for distribution. On 2026-12-18 the test
passed as UID 1000, no external routes, Ubuntu 22.04.5, system root read-only.
Installed baseline: original 0.2.2 desktop DEB from `272a5569`, SHA-256
`51c26e76eb1d534e4efdf3616a209aae20e60016e8529a3a2323985295b4a9d8`.
Existing input: the 14,930,682-byte 0.2.3 candidate from `7d22e7b6`, SHA-256
`a14e7553b1e5dbba65fce5f51f7ac1ec5c97e107856ef669274a9d8c3ae19a5b`.
The tested companion was built separately on the integrated `c91f341e` base;
the old distributed packages did **not** get those changes. Both installed binary
hashes and dpkg's installed 0.2.2 version were unchanged before/after staging.
No public feed, distro signing key, new installer package or system update was produced.
