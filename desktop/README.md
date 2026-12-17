# Relay RS native desktop

This is the native (no WebView) Relay RS window and system tray. Build with a stable Rust toolchain:

```sh
cargo build --release --locked --manifest-path desktop/Cargo.toml
```

The installer puts `relay-rs-desktop` beside its matching `relay-rs` command-line companion.
The desktop never launches the applications it lists or changes their environment.
It sends the same local requests the CLI exposes; subscription inputs go to stdin, never command
arguments, and the GUI does not display the companion's untrusted diagnostics. The optional
`--config <path>` must name the same profile used by the CLI.

- **Import:** paste a subscription URL or choose a local file.
- **Applications:** select apps from the running/saved list or use the native file picker.
  Select or clear rules without restarting apps. Rules are applied to new connections by the active backend.
- **Start/stop:** the window only reports active routing after an affirmative backend status.
- **Close:** when the system tray is available, closes the window and releases its GPU resources.
  Open the tray menu to reopen; **Stop routing and quit** verifies a stop before exiting.
- **Refresh:** updates the application inventory and current routing status. There is no background
  polling while the window is hidden. Linux tray display requires a desktop with StatusNotifierItem support.

Run the bridge tests with `cargo test --locked --manifest-path desktop/Cargo.toml`.
Build the development-only preview with `cargo run --manifest-path desktop/Cargo.toml --features preview -- --snap preview.png --scene routing` to render synthetic data;
it doesn't start the companion or test transparent routing. Windows end-to-end routing and tray
acceptance must be tested separately using the installed entry point.
