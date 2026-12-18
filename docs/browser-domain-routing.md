# Explicit browser-only domain routing

Use a dedicated browser profile that supports Proxy Auto-Config (PAC). Nothing is written to the OS proxy, routing table, an installed browser, or other apps. This is explicit opt-in for one browser profile, not transparent interception of an arbitrary running browser or executable. Use a separate Relay listen port from any other Relay listener. It shares the normal Relay engine and selected node from the same config. A listener and its PAC must be generated from the same profile and config; restart/reload both when changing them. A planned match is not live traffic. Optional [listener diagnostics](diagnostic-scope.md) report only connections that actually traverse the local listener, never traffic elsewhere on the machine.

```toml
[browser_profiles.work]
rules = [
  {kind = "exact", domain = "proxy-only.test", route = "proxy"},
  {kind = "suffix", domain = "example.test", route = "proxy"},
  {kind = "exact", domain = "direct.example.test", route = "direct"},
]
```

`relay-rs --config relay.toml run --browser-profile work` starts the local listener with only the profile policy (no built-in site lists or TUN). 
`relay-rs --config relay.toml browser pac work` prints the matching PAC. Deliver it to the browser using that browser's explicitly scoped PAC setting and a trusted PAC path/localhost server; if the browser supports a mandatory PAC mode, enable it to prevent browser-level fallback when the PAC itself cannot load. The selected proxy directive has no DIRECT alternative. Other domain requests in that browser do not go to the Relay listener. HTTPS uses the browser's normal CONNECT tunnel when proxied; no certificate changes or TLS MITM. UDP/QUIC interception is not provided. A different app that explicitly reuses this PAC or listener can use it, so this is not executable identity or admission control.

`relay-rs --config relay.toml browser trace work proxy-only.test` explains the configured policy, without logging request content, full URLs or credentials. Output distinguishes exact/suffix/default and direct or the selected managed source identity (legacy configurations use an ordinal), marks `live: false`, and does not imply the upstream is reachable. Exact host beats suffix; longer suffix beats shorter; the suffix matches its apex and dot-bounded subdomains, not lookalikes; unmatched is direct. The CI uses an isolated same-IP browser harness and a synthetic SOCKS exit; no real subscriptions or system proxy changes.

## Use from a separate Chromium profile

In **Split routing → Browser domains**, save the rules and start that exact revision. **Copy browser config** becomes available only when the profile identity, saved revision, and running local session match. It copies a Chromium-supported inline PAC URL after native clipboard success. It does not change browser settings or open a browser. For the dedicated profile, explicitly pass the copied value as a single argument:

```text
<Chromium executable> --user-data-dir="<new unused directory>" --proxy-pac-url="<copied configuration>"
```

Use a new data directory, not a regular browser profile, and don't paste the value into the browsing address bar. Don't set a system PAC. On Chromium, `file://` PAC URLs are [not supported by its PAC fetcher](https://chromium.googlesource.com/chromium/src/+/main/net/proxy_resolution/pac_file_fetcher_impl.cc). The inline approach does not need a second server or a local PAC file.

When that intact PAC is loaded, proxy-matching hosts have no DIRECT alternative. Unmatched and explicitly direct hosts follow the browser's own direct path. If the local listener stops, the selected proxy request fails; the ordinary direct path stays available. This is not a promise about a browser that ignored the config, an invalid/truncated PAC, or a restarted different listener using the same port. Chromium documents [possible direct fallback for a failed PAC load](https://chromium.googlesource.com/chromium/src/+/main/net/docs/proxy.md#fallback-for-failed-pac-fetches). Recopy and relaunch the isolated profile after changing/restarting the listener; do not keep reusing old config. An inline URL is capped at 24 KiB and contains the configured domains; don't publish it.

For a programmatic handoff, obtain the matching profile revision from `desktop browser-profiles` and local session from `desktop listener-status`. Send this body on stdin to `desktop browser-profile-handoff`:

```json
{"id":"work","if_revision":"<exact saved revision>","if_session":"<active local session>"}
```

The successful `handoff` receipt contains the same `id`, `revision`, and `listener_session`, plus `kind:"inline_pac_url"` and `config_url`. It reports `applied_live:false`: no browser adoption is inferred. Pass `config_url` as a single argument. A stopped/unverified listener, changed file revision, wrong session, or oversize config produces no URL.

## Editing profiles through the desktop/agent companion

All commands below apply only to the chosen companion config, never the system
proxy, an existing browser session, or a running listener. `relay-rs` is the
current compatibility CLI executable name. Start with:

```sh
relay-rs --config <file> desktop browser-profiles
```

The response lists `profiles: [{id,revision,rules}]`. Every success includes
`schema:1, ok:true, scope:"explicit_browser_profile", default_route:"direct",
applied_live:false`. Explicit rule/domain inputs necessarily appear in their own
profile; credentials, node endpoints and other configuration are not returned.

- **Save one profile:** send JSON to the stdin of `desktop browser-profile-save`,
  e.g. `{"id":"dev","if_revision":null,"rules":[{"kind":"suffix","domain":"example.test","route":"proxy"}]}`.
  New profiles accept a null/omitted revision. To edit an existing profile, first
  list it and supply its last returned `revision`; success returns `profile` and
  `changed`. Repeating the same rules at the current revision is a no-op.
- **Try a hostname:** send `{"id":"dev","hostname":"cdn.example.test"}` to
  `desktop browser-profile-trace`. The result contains `exit`, `rule`,
  `matched_domain` when present, and `live:false`. No web request is made.
- **Delete one profile:** send `{"id":"dev","if_revision":"<revision>"}` to
  `desktop browser-profile-delete`. It leaves other profiles untouched.
- If two cooperating writers edit the same profile, the stale writer exits 1 with
  `error:"browser_profile_revision_conflict"`, leaves the newer file intact, and
  should reload/reconcile. Independent profile edits share the config write lock
  but do not conflict. Writes are atomic and preserve unrelated TOML settings,
  comments, and file formatting (the edited rules themselves may be reformatted).

The next explicitly profiled listener and its matching PAC use these rules.
Saving/trying/deleting alone does not toggle proxying, lock a browser into using
a PAC, or prove an application is connected. Use an expressly scoped browser
PAC setting, and reapply the matching PAC and restart its listener when changing
an active configuration. Transparent per-process routing is a different feature.
Real browser and fault-path acceptance: see [the combined workflow](integrated-companion.md).
