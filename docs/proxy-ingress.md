# Explicit proxy-only ingress (CLI)

This is an explicitly started loopback endpoint for a client or an eventual Windows routing broker to use. It **does not** intercept applications, set an OS proxy, enable TUN, install a driver, or change the browser or general listener. Desktop application capture still reports unavailable. You do not need this mode for the existing browser PAC workflow.

```powershell
relay-rs --config relay.toml desktop proxy-ingress-start --port <unused-loopback-port>
relay-rs --config relay.toml desktop proxy-ingress-status
relay-rs --config relay.toml desktop proxy-ingress-stop --if-session <ingress-session>
```

Use a port different from the one in this project's general proxy settings. Start returns a JSON `proxy_ingress` receipt. Only `state: "running"` reports the verified `host`, `port` and `policy_revision`. It means that the owned controller confirmed the listener and proxy-only rules, not that the upstream is healthy or an OS app used the port. A previous or general-listener session cannot stop the current ingress. Restart the ingress explicitly to load a different saved exit; it does not hot-reload the existing general/browser session.

One separate core holds one designated exit from the saved source or local configuration; starting it does not fetch a runtime subscription URL. It receives only explicit clients on 127.0.0.1. It does not infer an executable identity or provide an authorization boundary by itself. An unselected application that isn't configured to use it never enters it. It ignores general hostname rules because those remain the job of the general/browser endpoint; a failed or UDP-incompatible exit cannot turn into direct traffic. Resolve split-routing policy outside this endpoint, and do not reuse it as the default user-facing browser port.

The generated policy has an unconditional selector rule followed by a reject rule. [Mihomo v1.19.35 skips UDP-incompatible rule targets and otherwise has a direct fallback](https://github.com/MetaCubeX/mihomo/blob/v1.19.35/tunnel/tunnel.go#L661-L717), so the terminal reject rule is required. A separate core also prevents two inbound ports from sharing [the same UDP client address/port NAT entry](https://github.com/MetaCubeX/mihomo/blob/v1.19.35/constant/adapters.go#L302-L312).

## Native Windows verification

Build the actual CLI for Windows using the locked dependencies. Run the following using an already verified native Mihomo v1.19.35; do not use any real source configuration or install anything. `<scratch>` is an existing, private, user-writable project test directory.

```powershell
py -3 tests/windows_proxy_ingress.py --cli <new-cli.exe> --engine <trusted-mihomo.exe> --expected-engine-sha <sha256> --scratch <scratch> --proof <receipt.json>
```

The fixture uses numeric loopback endpoints only. It exercises the same TCP/UDP target through separate direct and proxy ingress ports, sends UDP to both inbounds from one socket in both orders, closes the actual upstream, rejects a UDP-incompatible node, and keeps an existing direct stream and the general controller alive. It also compares the browser handoff bytes before and after starting/stopping the second ingress, with no browser launched. This verifies local ingress behavior, not live Windows app interception, a production provider, an installed upgrade, or game performance.

