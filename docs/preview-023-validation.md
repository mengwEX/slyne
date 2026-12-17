# Windows Preview 0.2.3 candidate gate

This is an **unreleased** x64 Windows Preview candidate, not an upgrade instruction, public binary, official updater feed, or Authenticode-signed installer.

## Native evidence

- Immutable build inputs: `7d22e7b6ecc4f3bff4721ad850a8bab485770b84` (`910101bb1ce005cda8ef2e875734bd5cefb557bf`). All 84 tracked files were matched before and after compilation on Windows with native Rust 1.100.1, MSVC 14.44.35207, Windows SDK 10.0.26100.0 and WiX 5.0.2. Preview 0.2.3 carries the live node controls from `b0ca5925`; the standalone CLI release version and stable installer definition were not bumped.
- Candidate MSI: 15,085,568 bytes; SHA-256 `82aa973d87b499242eeb74126e87410bd3dc2204e9afbb076d8b3ed8d5474325`. Both embedded x64 executables matched the build receipts and the desktop executable has its own icon. The extracted candidate companion exposes the native live-node status and apply commands.
- The genuine Preview 0.2.2 companion was extracted from the existing verified 0.2.2 MSI and run with an empty **temporary** profile. The offline publisher at `540587d941be5abe127502511f205e568fc36203` prepared the exact 0.2.3 MSI manifest; an in-memory throwaway key signed it, and the publisher verified and sealed it. The 0.2.2 companion showed the new version and staged the exact, same-digest MSI without launching it. The genuine 0.2.3 companion identified the offer as current and refused to stage it. Wrong key, signed wrong channel and a one-byte installer change were rejected; the prior staged bytes were not overwritten. The temporary feed/staged copy were cleaned up.
- The real MSI databases were read only. Both are per-user and non-elevated and preserve their Preview upgrade family, directory and component identities. The new ProductCode and PackageCode differ. The upgrade row selects the real 0.2.2 and not 0.2.3 itself. `RemoveExistingProducts=1501`, after `InstallInitialize=1500` and before `InstallFiles=4000` and `InstallFinalize=6600`. This is a [rollback-capable transaction schedule](https://docs.firegiant.com/wix/schema/wxs/majorupgrade/), **not** evidence of a successful installation, failure rollback, or rollback recovery on a real machine.

See [the native evidence receipt](evidence/windows-preview-0.2.3.json) for the package, payloads and observed checks. Nothing was installed, stopped, signed for production or published. Native UI behavior, actual install/rollback, macOS/Linux 0.2.3 and game/network performance are outside this gate.

## Run the read-only gate again

Run on Windows x64 with Python 3.11+ and known real prior/candidate MSI builds. Keep separate trusted build receipts for the SHA-256 of the two packages and both executables from each build. Use the actual release-mode Windows companion and Rune Preview build, bound with the existing `packaging/relay-desktop.wxs` and version from `desktop/Cargo.toml`. Do not try to start the candidate MSI for this test.

Build the offline `preview_manifest` example with its pinned `Cargo.lock` in a separate checkout of the publisher commit above. Build [the test-only signer](../tests/fixtures/windows_preview_fixture_signer.rs) with that same project's pinned `ring` dependency (for example, put a copy in `examples/` only within the disposable publisher checkout and build it as an example). This helper generates a fresh key per invocation; it does not accept a production key or write private key bytes. Do not put the helper, its temporary test trust, or its output in an installer or official feed.

```powershell
python -I tests/windows_preview_validation.py `
  --old-msi $previousMsi --old-version '0.2.2' --old-sha $previousMsiHash `
  --old-cli-sha $previousCliHash --old-gui-sha $previousGuiHash `
  --new-msi $candidateMsi --new-version '0.2.3' --new-sha $candidateMsiHash `
  --new-cli-sha $candidateCliHash --new-gui-sha $candidateGuiHash `
  --publisher $publisherExe --fixture-signer $testSignerExe --scratch $emptyProjectScratch
```

This opens the MSIs read-only, extracts their cabinets without Windows Installer registration, and confines check/stage interactions to a new local temporary profile. No online feed, real profile, auto-install, rollback execution or OS trust changes are part of the test. Re-bind or platform-signing changes the MSI bytes; generate fresh receipts before testing that artifact.
