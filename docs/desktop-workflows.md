# Slyne desktop: working paths and limits

The native window keeps source maintenance separate from choosing an exit. A saved preference, a running process and an observed connection are different facts; the app must never substitute one for the other.

| Job | Where | Evidence |
| --- | --- | --- |
| Point Slyne at an existing local engine | Overview → Engine settings, or Settings → Local engine | Choose the trusted local Mihomo executable, review the file name, then save for the next run. Status distinguishes no selection, unchecked legacy command, file present or missing, and unsupported input. The picker never downloads or launches anything. Finding the file does not prove compatibility or enable OS app routing. |
| Change a preferred exit | Top-bar preferred exit or Nodes; filter by source, search, select | Two sources can both call a node `Central`. The exact source–node key is saved. Reopening retains it; disappearance warns rather than falling back to another source. A preference is explicitly **not** proof of a changed running exit. |
| Maintain a plan | Proxy sources; add a source from a one-use HTTPS address or local file, expand it, refresh its nodes and provider-reported plan | The source table shows remaining/total and expiration; the detail shows provenance, import time, expiry and reset. Missing stays unknown. Remote refresh is user-initiated and uses a one-time private address. The URL is not retained; no login, purchase, background fetch or automatic provider query is implicit. Legacy companions without the capability only offer file import. |
| Inspect traffic | Overview → Traffic & logs | The rate and bounded 60-second plot only use real, scoped measurements while visible. Cold start collects samples instead of drawing fake history; stop/unavailable clears stale measurement. Byte counters and event types reflect this listener, not unobserved OS traffic. |
| Configure application rules | Rules → Applications | Saving the exact executable in a profile does not imply interception, PID identification or an injected process. No ordinary game or existing app is relaunched. |
| Configure browser rules | Rules → Browser domains | Create a named policy; add, edit, or remove exact or subdomain-inclusive rules, and set each to proxy or direct. Other domains go direct. Save checks the revision of this exact profile. A separate hostname preview shows policy logic, not a live decision. Profile deletion requires explicit confirmation. |

The standard decorated 1024×680 window follows system light/dark appearance and the first supported system language (English or Simplified Chinese, not a forced mapping for Traditional Chinese). Keyboard focus and text labels accompany navigation icons. Compact widths use an icon rail with help text. Source and node names are data, never translated. `Slyne` is the display name; this commit does **not** rename the companion binaries, profile storage, MSI upgrade identity, desktop file ID or release channel. The Linux desktop package homepage uses the renamed private repository. No installer or signed release is produced here.

[Nodes also checks an opted-in running local listener](live-node-selection.md#desktop-workflow). **Save** sets the next-launch preference; **Use now** explicitly switches new TCP connections after the current listener confirms it. The overview shortcut remains a saved-exit chooser; provider plans and listener activity have their own pages.

For automation, use the same selected profile for both commands: `relay-rs --config /absolute/path/to/relay.toml desktop engine-status` returns a metadata-only state and revision. Send `{"path":"/absolute/path/to/an/already-installed-engine","if_revision":"<revision>"}` to the stdin of `relay-rs --config /absolute/path/to/relay.toml desktop engine-set`. If the selection changed between reading and saving, read again and make a new explicit choice. The API does not return the private path or act on a running listener. Existing manually configured command names still work with explicit CLI `check`/`run`; the settings screen does not search for them. The existing engine runtime validation still happens at the explicit `check`/`run` entry point.

## Repeat the native checks

Build the desktop with the Rune `preview` feature; the flag enables event replay, not synthetic data in the following checks. Build a compatible real CLI with multi-source, allowance and diagnostics support. Each test creates its own disposable profile. Optional PNG output is evidence from the renderer, not an installer or a user-machine test.

```sh
python3 tests/desktop_workspace_ui.py "$DESKTOP" "$COMPANION" --out "$ARTIFACTS" --theme light --scale 1.5
python3 tests/desktop_allowance.py --gui "$DESKTOP" --cli "$COMPANION" --out "$ARTIFACTS"
python3 tests/desktop_observed.py --gui "$DESKTOP" --cli "$COMPANION" --engine "$VERIFIED_MIHOMO" --fixture tests/diagnostic_scope.py --out "$ARTIFACTS" --history-seconds 65
python3 tests/desktop_browser_policy.py --gui "$DESKTOP" --cli "$COMPANION" --engine "$VERIFIED_MIHOMO" --fixture tests/browser_profile.py --chromium "$TEST_CHROMIUM" --out "$ARTIFACTS"
```

The first checks two same-named nodes, file replacement, preference persistence, disappearance and actual session operations. The second imports provider data through the UI, verifies 7/10 GiB and the provider’s UTC expiry in one source, and verifies the second source remains unknown. The third sends real bytes through direct and proxy loopback fixtures and samples a real redacted TCP routing event before verifying stopped-state clearing. When a test passes on Linux it does not prove Windows capture, game latency, signed installers or that traffic bypassing Slyne was observable.

The browser-policy test commits a real rule via the native UI. It then uses **the same saved profile** (not a test rewrite) to generate a PAC, connects one new disposable Chromium instance explicitly and checks two hostnames resolving to the same loopback IP against independent HTTP and SOCKS observations. Only the proxy-marked host reaches the gateway; the other only reaches the direct origin. The form does not reconfigure browsers already running, other apps, the operating system, or games. No personal browser data or provider subscription is required.

The backend contract used by the rule test is present at `1632e730c6fe8ebc323435aeae427515d08cbb38` or a compatible descendant. An older companion without this contract must not show fake save or apply results.

## Source refresh acceptance

`tests/desktop_source_https.py` is a separate full native GUI/CLI/TLS test for a one-use HTTPS address. The test takes a local TLS server certificate/key, a **standalone test-only companion** that accepts only that ephemeral loopback CA at 127.0.0.1, and an unmodified production companion. See the provider backend test instructions for building this disposable acceptance fixture. No CA, private key, URL or extra trust flag is compiled into the release or installed on the host.

It asserts **zero** requests before explicit submission, is source-specific, changes both node and reported allowance from 7/10 to 4/10 GiB, preserves the last good snapshot after a 503, insists that the unmodified release rejects the fixture CA, and clears stale quota to unknown on a valid refresh without metadata. The URL and unrecognized raw metadata are absent from persisted source data, application logs and accessibility text. Provider-supplied node configuration remains part of the ordinary private profile; this is not a claim that a node needs no credential. Testing an ephemeral loopback API does not assert actual subscription availability or provider accuracy.
