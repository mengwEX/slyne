# Explicit browser-only domain routing

Use a dedicated browser profile that supports a Proxy Auto-Config (PAC) file. Nothing is written to the OS proxy, routing table, an installed browser, or other apps. This is explicit opt-in for one browser profile, not transparent interception of an arbitrary running browser or executable. Use a separate Relay listen port from any other Relay listener. It shares the normal Relay engine and selected node from the same config. A listener and its PAC must be generated from the same profile and config; restart/reload both when changing them. A planned match is not live traffic. Optional [listener diagnostics](diagnostic-scope.md) report only connections that actually traverse the local listener, never traffic elsewhere on the machine.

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
