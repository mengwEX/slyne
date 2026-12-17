# Explicit browser-only domain routing

Use a dedicated browser profile that supports a Proxy Auto-Config (PAC) file. Nothing is written to the OS proxy, routing table, an installed browser, or other apps. This is explicit opt-in for one browser profile, not transparent interception of an arbitrary running browser or executable. Use a separate Relay listen port from any other Relay listener. It shares the normal Relay engine and selected node from the same config. A listener and its PAC must be generated from the same profile and config; restart/reload both when changing them. There is no observed live connection or bandwidth reporting in this slice.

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

`relay-rs --config relay.toml browser trace work proxy-only.test` explains the configured policy, without logging request content, full URLs or credentials. Output distinguishes exact/suffix/default and direct or selected node ordinal, marks `live: false`, and does not imply the upstream is reachable. Exact host beats suffix; longer suffix beats shorter; the suffix matches its apex and dot-bounded subdomains, not lookalikes; unmatched is direct. The CI uses an isolated same-IP browser harness and a synthetic SOCKS exit; no real subscriptions or system proxy changes.
