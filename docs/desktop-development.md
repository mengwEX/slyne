# Desktop development

This development branch is not a release. The current 0.1 CLI and its
explicit opt-in global TUN mode remain separate from desktop app routing.
Desktop Start must refuse when no verified app-routing backend is available;
it must not fall back to global routing or spawn a selected application.

## CLI contract

`relay-rs desktop {status,start,stop,apps}` returns a single versioned JSON
object. `select` and `import` take a JSON object on stdin, not argv.
`--config` can point to a fixture; without it desktop uses the current user's
settings directory (on Windows, LocalAppData/RelayRSPreview/relay.toml for the Preview install, or LocalAppData/RelayRS/relay.toml for the standalone CLI).
Selection works by full executable path. `applied_live: false` means the
selection was saved, not applied to traffic. A subscription import does not
start, stop, or restart networking. It stores the local subscription snapshot,
not the source URL; updating it requires importing again.

For the signed, opt-in Windows Preview update channel see [Preview updates](preview-updates.md).

## Release gate

1. On Windows, start two instances of distinct fixture executables before
   Relay. Neither receives proxy environment variables. Establish a control
   flow from each, plus a continuous unselected UDP flow.
2. Start Relay and select the first executable. Verify only its new supported
   connections pass through the intended local proxy. Test IPv4/IPv6 and
   TCP/UDP/DNS separately; identify unsupported traffic explicitly. Verify the
   second executable and the UDP control do not enter the proxy path. Do not
   use changes to global proxy, a catch-all tunnel, or a game process to
   substitute for this isolation proof.
3. Deselect the first app. Its next connections are direct. Existing streams
   must not be described as migrated; measure and report what happens.
4. Verify one running instance, window close to tray, tray restore and quit,
   stop-on-quit, crash recovery, and no durable network changes after exit.
5. Build and verify installers independently of runtime support for each OS.
