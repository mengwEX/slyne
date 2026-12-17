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
{"schema":1,"channel":"preview","target":"windows-x64-msi","upgrade_code":"c68b50af-07d5-4cc9-938f-372def61e483","version":"0.2.2","installer_name":"relay-rs-0.2.2-windows-x64-desktop-preview.msi","installer_sha256":"<sha256 in hex>","installer_size":123456}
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
