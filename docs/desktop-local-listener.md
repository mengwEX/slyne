# Local proxy in the desktop

Start with a trusted Mihomo installation and a usable configured source/selected node. In **Split routing → Start local proxy**, Slyne starts the same loopback engine and uses the same saved routes as the CLI. The verified address is shown next to the stop button. Enter that address in the apps that should use it. The UI does not change system proxy settings, launch those apps, change DNS or install a driver. The separate **app capture unavailable** indicator means exactly that.

**Rules → Browser domains** keeps the start/stop controls beside the selected saved rules. **Start proxy with these rules** loads exactly that saved revision into the local listener. The status is based on a checked session and rule revision, not on saving, testing a hostname, or seeing an open port. An explicitly configured browser using the matching PAC sends selected sites to Slyne. The rule lookup is exact host, then longest matching suffix, then direct by default. Refresh the PAC when changing the browser’s rules; starting does not reconfigure existing browsers, the OS, or other apps.

An unsaved edit stays a draft, and saving an update does not change the already-running session. If the older rules are still loaded, the pane shows that distinction. Stop that exact session explicitly (this disconnects traffic using it), then start the saved version. It cannot stop a listener for a different profile, or turn an unverified reply into “loaded.” Use the refresh control to resolve an external change. **Preview route** is still a rule lookup, never evidence of an observed connection. See [browser setup and rule precedence](browser-domain-routing.md).

The domain-rule pane can also copy a [revision- and session-checked inline browser configuration](browser-domain-routing.md#use-from-a-separate-chromium-profile); clipboard success does not mean a browser adopted it. Nothing is configured in the OS or any installed browser.

**Connections & logs** shows the existing redacted, authenticated engine observations. Throughput covers only this listener, not the computer. Closing to the tray leaves it running; **Stop local proxy and quit** also closes the owned session. Failure to confirm stop is not a success.

## Agent/terminal

```text
relay-rs --config relay.toml desktop listener-start
relay-rs --config relay.toml desktop listener-status
relay-rs --config relay.toml desktop diagnostics
relay-rs --config relay.toml desktop listener-stop --if-session <current-session>
relay-rs --config relay.toml desktop listener-start --browser-profile work --if-profile-revision <saved-revision>
```

These commands emit JSON. `local_listener.scope == "managed_loopback"`, `state == "running"`, and a nonempty verified `session` identify the managed local proxy. The independent top-level `desktop status` values `running:false, mode:"unavailable"` describe **transparent application routing**. An open port, selected executable, saved policy, or foreground `relay-rs run` started separately is not a managed session. Stop never looks up or terminates a process by port or PID. The unguarded CLI stop is an intentional request to stop the current session; use `--if-session` when acting on a previously displayed one.

The companion reuses the existing rule generator, optional browser profile, selected provider, live selector when provided by that source store, and redacted diagnostics. A per-profile OS lock owns the supervisor; a pinned HTTPS control connection verifies the same controller and expected non-TUN mixed port. Two concurrent lifecycle mutations do not race, and a request to stop an earlier session cannot stop its replacement. No new proxy protocol or system service is installed. The supervisor owns child process handles; Linux additionally binds their lifetime to the parent and Windows uses a kill-on-close job. macOS abrupt process termination has not been validated; do not infer recovery there from normal stop.

## Acceptance

[Real Linux verification](evidence/local-listener-linux.json) covers both directions of the product path, not a simulated backend. The test drives Rune controls with its genuine adjacent companion, and separately clicks **the mapped native X11 window** with OS pointer events on an isolated virtual display. It compares returned payloads from an actual Mihomo listener, a private test SOCKS service and a private direct origin; no production provider, internet traffic, OS-wide proxy, human game or user desktop is involved. The CLI suite checks stale session/revision, another party's existing listener, stop and fresh start. The graphical path and core on Windows and macOS require separate verification; this branch is not a released installer and does not enable transparent Windows app capture.

For reproduction use `tests/desktop_managed_listener.py --cli … --engine … [--gui … --xvfb …] --proof …` inside a **dedicated** Linux PID/mount/network namespace with loopback only, private DNS (`/etc/resolv.conf` inside the namespace pointing at `127.0.0.1`), and these local names in that namespace's hosts file: `relay-node-fixture.test`, `ordinary.slyne.test`. The harness serves authoritative loopback-only DNS for these names and ephemeral synthetic endpoints. For Rune replay build the desktop with `--features preview`; the independent X11 path runs the unmodified normal entry point with just `--config`. The X11 server is private to that no-uplink namespace and uses a disposable MIT cookie.

[Browser policy activation verification](evidence/browser-policy-activation-linux.json) separately checks exact saved and running revisions, rejects launch without a source, exercises explicit stop and start, and probes both real local data paths before and after a rule change.
