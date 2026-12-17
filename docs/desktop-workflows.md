# Slyne desktop: working paths and limits

The native window keeps source maintenance separate from choosing an exit. A saved preference, a running process and an observed connection are different facts; the app must never substitute one for the other.

| Job | Where | Evidence |
| --- | --- | --- |
| Change a preferred exit | Top-bar preferred exit or Nodes; filter by source, search, select | Two sources can both call a node `Central`. The exact source–node key is saved. Reopening retains it; disappearance warns rather than falling back to another source. A preference is explicitly **not** proof of a changed running exit. |
| Maintain a plan | Proxy sources; add or replace a local source file, expand its row, inspect or import provider metadata | The source table shows remaining/total and expiration; the detail shows provenance, import time, expiry and reset. Missing stays unknown. No provider login, purchase or external account query is implicit. |
| Inspect traffic | Overview → Traffic & logs | The rate and bounded 60-second plot only use real, scoped measurements while visible. Cold start collects samples instead of drawing fake history; stop/unavailable clears stale measurement. Byte counters and event types reflect this listener, not unobserved OS traffic. |
| Configure application rules | Rules → Applications | Saving the exact executable in a profile does not imply interception, PID identification or an injected process. No ordinary game or existing app is relaunched. |
| Configure browser rules | Rules → Browser domains | Create a named policy; add, edit, or remove exact or subdomain-inclusive rules, and set each to proxy or direct. Other domains go direct. Save checks the revision of this exact profile. A separate hostname preview shows policy logic, not a live decision. Profile deletion requires explicit confirmation. |

The standard decorated 1024×680 window follows system light/dark appearance and the first supported system language (English or Simplified Chinese, not a forced mapping for Traditional Chinese). Keyboard focus and text labels accompany navigation icons. Compact widths use an icon rail with help text. Source and node names are data, never translated. `Slyne` is the display name; this commit does **not** rename the companion binaries, profile storage, MSI upgrade identity, desktop file ID or release channel. The Linux desktop package homepage uses the renamed private repository. No installer or signed release is produced here.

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
