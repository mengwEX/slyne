# Preview updates

Windows x64 Preview can check a locally configured, Ed25519-signed manifest and
verify a manually downloaded installer. The app does not contact GitHub by
default, download installers, run them, embed tokens or bypass platform trust.
On macOS and Linux the preview GUI reports this verification path unavailable.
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

The publisher utility is built separately. It is **not** shipped in any installer, does not own a signing key, and has no upload, networking, or install step. From a reviewed checkout:

### 1. Prepare the document on Windows

Build the utility with locked dependencies. Pass it the final MSI from a publisher-controlled, ordinary local directory and the SHA-256 from the **independent, trusted build receipt for those final bytes**. If release policy requires Authenticode, complete and verify platform signing first and use the corresponding final checksum. Do not compute the expected hash from an unknown download merely to get it through the checks.

```powershell
cargo build --locked --offline --release --example preview_manifest
$publisher = 'C:\build\slyne\target\release\examples\preview_manifest.exe'
& $publisher prepare --msi 'C:\build\out\relay-rs-0.2.3-windows-x64-desktop-preview.msi' `
    --expected-sha256 '<64 hex digits from trusted release receipt>' --after 0.2.2 `
    --out 'C:\build\out\document.json'
```

`prepare` checks the supplied digest before Windows Installer reads a temporary snapshot of it. It verifies the Preview UpgradeCode, the x64 MSI template, the product name, per-user default, expected companion and desktop file entries, embedded-cabinet declarations, the numeric version and canonical filename. It refuses a version not newer than the explicit `--after` floor. It never opens an installation session, reads installed/user settings, extracts or executes packages, or edits the source MSI. The metadata comes from the [read-only Windows Installer APIs](https://learn.microsoft.com/windows/win32/api/msiquery/nf-msiquery-msiopendatabasew). A correct hash and these metadata checks do **not** attest the executable contents, verify Authenticode, or substitute for reviewing the package and receipts.

### 2. Return a detached signature from the offline signer

Keep the preview-channel Ed25519 private key with the publisher or key custodian, never in this repository, on a CI runner, or in the Slyne profile. The custodian reviews the release receipt and signs the **exact bytes** of `document.json`. Example on a custodian console with [OpenSSL 3](https://docs.openssl.org/3.3/man1/openssl-pkeyutl/#ed25519-and-ed448-algorithms):

```sh
openssl pkeyutl -sign -rawin -inkey /secure/preview-ed25519.pem -in document.json -out signature.bin
```

Do not parse or reserialize the document, change the line endings, or add a BOM/newline. The signature is raw binary (64 bytes). Confirm the raw 32-byte public key by a separate trusted channel; do not get it from the feed or infer it from GitHub access. Only the signature and public key are needed by the next step.

### 3. Seal locally

```powershell
& $publisher seal --document 'C:\build\out\document.json' `
    --signature 'C:\build\out\signature.bin' --public-key '<64 hex digits of confirmed raw key>' `
    --out 'C:\build\out\relay-preview-signed.json'
```

`seal` checks the detached signature over the unmodified bytes, validates the enveloped package identity with the **same parser as the updater**, and refuses to overwrite any preexisting output. `prepare` uses Windows Installer and requires Windows; the `seal` implementation uses no Windows MSI APIs. The offline native acceptance here covers Windows x64. Keep the source, signer and output directories private. On Windows all supplied paths must be absolute ordinary paths on a fixed drive, with no network paths or reparse points. Do not publish or configure a feed until the release and its signer have been authorized. A successful development run is not a release.

### Offline native acceptance

The existing Windows packaging CI has a separate real-package staging test. The publisher's integration test can instead be run without installation, network access, or production credentials:

* Use the independently verified 0.2.2 x64 Preview and a real, unmodified 0.2.2 companion from the corresponding build. Set `SLYNE_TEST_VERIFIED_PREVIEW_MSI`, `SLYNE_TEST_VERIFIED_PREVIEW_SHA256` and `SLYNE_TEST_PREVIEW_CONSUMER` to those paths and the independently verified final hash.
* Build `preview_manifest` and set `SLYNE_TEST_PUBLISHER` to its absolute path.
* Build three disposable, explicitly non-installable MSIs using WiX 5 and local copies of the repository templates. In the disposable template copies add `<Launch Condition="0" Message="Metadata-only fixture; installation is blocked." />` inside each `Package`. Use **plain text sentinel files** named `relay-rs.exe` and `relay-rs-desktop.exe` as payloads. Do not run any of these MSIs. Use `Version=0.2.3` and the name `relay-rs-0.2.3-windows-x64-desktop-preview.msi` in three separate directories: `packaging/relay-desktop.wxs` with `-arch x64` (set `SLYNE_TEST_INERT_NEXT_MSI`), the same template with `-arch x86` (`SLYNE_TEST_INERT_X86_MSI`), and `packaging/relay.wxs` with `-arch x64` and `Payload` pointing to the CLI sentinel (`SLYNE_TEST_INERT_STABLE_MSI`). The desktop template receives `Cli`, `Desktop` and `Icon`.
* With the normal user environment and an isolated temporary directory, run `cargo test --locked --offline --test preview_publisher -- --ignored --exact publisher_and_unmodified_consumer_round_trip`.

The test generates a throwaway Ed25519 key in memory, verifies the exact 0.2.2 package reports `current`, and checks that the inert future package stages byte-for-byte only with a valid envelope. It covers wrong package family, wrong architecture, changed bytes at the source and at staging, incorrect signer or edited document, wrong name, older/equal release floor, reproducible document contents, no clobber, and unchanged fixture config. No private feed, registered products, production certificate, or new release is involved.

This workflow was exercised offline on x64 Windows against the unmodified 0.2.2 companion and a companion rebuilt with the shared parser. Both passed the end-to-end test, and the three existing updater tests also passed. These checks used only a throwaway key and intentionally blocked future fixtures. No signing or publishing arrangement was created.
