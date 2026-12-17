# Explicit live node switching

The normal desktop/agent `node-select` action still saves the choice for the next start. It does not reroute anything that is currently running. Use an opt-in local listener for live switching. This mode is not compatible with TUN and does not install a driver, set an OS proxy, route games, or alter app capture.

1. Import named sources and save an initial node with `relay-rs desktop sources` and `relay-rs desktop node-select` (on stdin: `{"source_id":"...","node_id":"..."}`).
2. Start `relay-rs run --live-nodes` for this same configuration. It freezes at most 128 imported nodes for that session. It uses a fresh authenticated, pinned TLS controller on loopback; it will not enable a controller on a network interface or inherit local proxy settings. Traffic observation still requires its separate `--diagnostics` option.
3. Read `relay-rs desktop node-status`. When `state:"active"`, `current` and `session_id` were read from the owned selector. The `loaded` list is the frozen roster, not a guarantee that a source has not changed since start. Match a node by the pair `source_id`/`node_id`, not its label.
4. Explicitly execute `relay-rs desktop node-apply` with the same session and observed previous choice:

```json
{"if_session":"<session_id from node-status>","if_current":{"source_id":"work","node_id":"<current id>"},"target":{"source_id":"personal","node_id":"<next id>"}}
```

`applied_live:true` here requires a successful readback from the verified selector, including after a change. It is **not** evidence of node health or a successful real connection. The reply says `persisted:false`: use the separate `node-select` command if the new choice should also be the next startup preference. No change is attempted when the known session/current selection changed or the requested node is missing from either the frozen roster or current source snapshot. A removed/replaced running node stays where it was until the person explicitly switches or restarts; the status flags that mismatch. Restart to load additions or changed nodes. Full source imports, connections, and secrets do not appear in the status response.

On a timeout after a possible change, `live_node_switch_unconfirmed` means read `node-status` again. It does not mean the old node certainly remained selected. There is no silent retry, other-node fallback, direct fallback for the proxy-selected group, or update to saved configuration. Unknown/unmatched traffic keeps the original direct rule; it is not included in the switch. The selector's empty fallback is explicitly REJECT and is verified before the session is offered.

New TCP dials after confirmation select the new route. Already established streams are not cut or moved by the switch. In-flight dials may have already chosen an earlier route. This is scoped to the Relay-owned local listener and the tested TCP paths; it is not a claim about remapping already-open browser sockets, UDP, transparent Windows routing, or game latency. See [Mihomo's selector API](https://wiki.metacubex.one/en/api/#proxiesproxies_name) and [its dial-time selector in v1.19.35](https://github.com/MetaCubeX/mihomo/blob/v1.19.35/adapter/outboundgroup/selector.go).

## Desktop workflow

Open **Nodes** from the saved-exit shortcut or sidebar. The running-exit strip reads the most recently verified local listener; **Check** rereads it. **Save** stays a next-launch preference. **Use now** is shown for a different node only when it belongs to a verified, opted-in running session. The current running row is labelled separately. The desktop never starts this mode on your behalf: enable it in the foreground CLI as described above.

Switching is not confirmed just because a button was pressed. The window reads the selector again after an explicit apply and only confirms it if the same session reports the requested node. If another client changed the current node, the process restarted, or the response was uncertain, it shows the new readback (when available), asks you to review it, and never retries the switch on its own.

## Offline acceptance

Use the built companion, independently verified Mihomo and a disposable loopback-only Linux namespace. No provider subscription or real upstream is needed:

```sh
fixture_hosts=$(mktemp)
trap 'rm -f -- "$fixture_hosts"' EXIT
printf '%s\n' '127.0.0.1 localhost relay-node-fixture.test' '::1 localhost' > "$fixture_hosts"
unshare --user --map-root-user --net --pid --fork --kill-child --mount --propagation private \
  bash -euc '
    ip link set lo up
    test -z "$(ip route show)"
    mount --bind "$1" /etc/hosts
    mount -o remount,bind,ro /etc/hosts
    python3 tests/live_node_selection.py "$2" "$3"
  ' fixture "$fixture_hosts" /path/to/relay-rs /path/to/mihomo
```

The test imports two same-label nodes from distinct sources, chooses by ID, saves without changing the live route, switches a real SOCKS gateway for new TCP, and holds existing routes open. It exercises a rejected target, a stale prior choice, a refused live exit, a source replacement, and a stale session after restart. It measures direct and each SOCKS fixture independently. The selected domain is also reachable on the direct fixture, so a silent direct fallback would be observable rather than merely failing DNS.

The fake hostname mapping is visible only inside the disposable private mount namespace; the real `/etc/hosts` is not edited. Verified in an ordinary-user Linux WSL2 namespace on the target Windows computer using Mihomo 1.19.35 and a locked offline CLI build. The installed releases were not changed by this work.

### Native desktop replay

Also build `desktop/Cargo.toml` with `--features preview` and run `tests/desktop_live_nodes.py` inside the **same** private namespaces, with the pinned CLI, GUI and engine. Substitute the following for the Python command in the example above (passing absolute paths):

```sh
python3 tests/desktop_live_nodes.py --gui /path/to/relay-rs-desktop \
  --cli /path/to/relay-rs --engine /path/to/mihomo --fixture tests/live_node_selection.py
```

This plays the real Rune input callbacks against the adjacent real companion. It checks duplicate labels with different source IDs, verifies that saving does not switch a real route, explicitly applies a runtime exit, and confirms new and held TCP paths independently. A competing real CLI change produces a stale-choice warning instead of a successful apply claim. With the local listener stopped, the running action disappears but the saved preference remains. These are isolated headless-native renderer and local engine tests, not a newly installed desktop, a real provider, or transparent Windows routing. The preview input driver is for development only.
