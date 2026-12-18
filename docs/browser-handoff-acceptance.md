# Browser handoff acceptance

Build the CLI and desktop with the locked dependencies, placing both binaries in the same directory. The GUI test entry needs the desktop's `preview` build feature for geometry calibration; the window that copies configuration uses the normal desktop entry point. Use the verified upstream Mihomo fixture engine, a pinned [Chrome for Testing](https://googlechromelabs.github.io/chrome-for-testing/) binary, OpenSSL, and Xvfb.

```sh
cargo build --offline --locked
cargo build --offline --locked --manifest-path desktop/Cargo.toml --features preview
unshare --user --map-root-user --net --pid --fork --kill-child bash -euc '
  ip link set lo up
  python3 tests/browser_https_profile.py --relay "$1" --gui "$2" --engine "$3" \
    --chromium "$4" --openssl "$5" --xvfb "$6" --proof "$7" --linux-nested-sandbox
' fixture "$PWD/target/debug/relay-rs" "$PWD/target/debug/relay-rs-desktop" \
  /path/to/mihomo /path/to/chrome-headless-shell /usr/bin/openssl /path/to/Xvfb /tmp/slyne-handoff-evidence
```

The actual authenticated X11 window starts the saved rules and copies their active version. Chromium receives that native clipboard value, not a substituting handwritten PAC. The SOCKS and HTTPS fixtures distinguish direct and proxied requests at the same IPv4 address and port. The test includes a different certificate that the isolated browser does not trust, a refused upstream, and a stopped local listener; no intercepted TLS or OS/default browser trust changes. The test-only SPKI pin is confined to the private Chromium process. Stale revisions and sessions yield no inline config. The nested-sandbox switch is fixture-only; the script refuses any namespace with a non-loopback network interface.
