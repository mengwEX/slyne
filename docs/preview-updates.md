# Preview updates

Windows x64 Preview can check a locally configured, Ed25519-signed manifest and
download an offered installer on request, or verify a file already downloaded. The app does not
contact GitHub by default, run installers, embed tokens or bypass platform trust.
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
the manifest and installer through your normal authenticated channel, or explicitly
configure a directly reachable HTTPS feed. For downloads the signed installer filename
must be a literal sibling of the manifest on the same HTTPS origin. Neither request
follows redirects (including to a CDN); there is no URL override in the manifest or
download command. A publisher can use a private TLS CA by setting optional
`tls_ca_pem` to the PEM public CA certificate in this same trusted configuration;
it becomes the sole TLS root for requests to that feed. Never store a private TLS or
manifest signing key here. Local-file feeds allow checking and manual verification only. Keep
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

For a trusted HTTPS feed, **Settings → Updates → Check for updates → Download and verify**
streams up to 128 MiB; checks the signed size and SHA-256; and reads the real MSI
database to verify x64, per-user scope, Preview family, product and numeric version.
Nothing enters `verified-updates` before those checks pass. The resulting absolute
path is for manual installation. A changed URL, signing key, TLS root or offer
requires a new check. Already-present files are not overwritten.

For agents, `relay-rs desktop update-check` returns a `download_offer` for a newer
HTTPS package. Pass exactly `{"offer":"<download_offer>"}` on stdin to
`relay-rs desktop update-download` and read `staged_installer` from a verified
receipt. `auto_install` is always false. A default publisher feed/key is not
installed by this source change.

Offline CLI: `relay-rs desktop update-check` and `relay-rs desktop update-stage`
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
