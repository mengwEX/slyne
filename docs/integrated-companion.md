# Integrated companion (private development)
The four former work branches are now one Rust companion. This commit does not
install anything on a workstation, enable OS-wide interception, sign/distribute
new installers, or replace the native UI. Use the desktop's **same explicit**
`--config` path for every command. To try with disposable inputs:

1. `desktop source-import` accepts a local source export or direct HTTPS subscription plus stable source ID and label
   as JSON on stdin. `desktop sources` returns sources and opaque source-local node IDs;
   `desktop node-select` saves a source ID + node ID. A saved preference takes effect on
   the **next engine launch**. Loss of the selected node fails closed rather than
   substituting a same-named node/other source/direct path.
2. `desktop source-refresh` obtains nodes and any provider-reported quota/expiry
   from one explicitly requested HTTPS response. Its address is supplied on stdin
   each time and is not remembered or polled. `desktop source-allowance` still
   accepts an offline metadata export. [Missing fields](provider-allowance.md)
   remain unknown, genuine zero can mean exhausted, and neither is inferred from
   traffic counters.
3. [Browser profiles](browser-domain-routing.md) use exact and label-boundary suffix
   domain rules. `desktop browser-profiles` lists policies; `desktop browser-profile-save`
   edits one policy at its known revision, without overriding another writer.
   Give only the chosen test browser an emitted PAC. Its default is
   DIRECT, outside Relay; its matched proxy rules have no fallback. `browser trace`
   explains the saved rule, not a live connection. For an inventory-backed target,
   it now returns `source_preference` (`source_id`, `node_id`, available/missing,
   or unselected), not a misleading legacy ordinal. PAC matching requires the
   explicitly configured browser, not transparent process identification.
4. Launch the chosen configuration with both:
   `relay-rs --config <path> run --browser-profile <name> --diagnostics`.
   The CLI runs a fresh explicitly enabled local diagnostics session bound to its
   own engine. `desktop diagnostics` observes only traffic that *traverses that listener*.
   Browser direct traffic goes around it. No state means unknown (null), not an observed
   zero. `desktop diagnostic-logs` samples redacted new engine events, not historical
   or OS-wide logs. The normal CLI also suppresses the engine's unredacted stdout
   and stderr; even a refused connection must not print the node or destination
   on the terminal. Details: [scope](diagnostic-scope.md).
5. `desktop update-check` never fetches or installs a package by default. The
   signed preview update path is currently supported only for Windows x64 MSI,
   as documented in [preview updates](preview-updates.md). Production signing
   and a feed are not part of this integration.

### Running the same binary through the workflow

Use an explicitly trusted, locally supplied Mihomo v1.19.35 executable and a fresh
test config only. Each fixture uses ephemeral localhost endpoints and removes
only its temporary files; none changes the platform proxy, TUN, routes, or DNS.
```sh
cargo test --locked
cargo build --locked
python3 tests/multi_source.py target/debug/relay-rs /path/to/mihomo
python3 tests/diagnostic_scope.py target/debug/relay-rs /path/to/mihomo
python3 tests/browser_profile.py target/debug/relay-rs /path/to/mihomo
python3 tests/core_workflow.py target/debug/relay-rs /path/to/mihomo
```
For the two browser tests, install Chrome and a matching local chromedriver, or provide a
pre-existing Python Playwright installation and local Chromium binary with
`--playwright-chromium /path/to/chromium`. The combined scenario imports two
same-label nodes, saves the *second* source, imports quota only for it, produces
a PAC from rules saved via the **desktop JSON contract** (never a hand-written
rule fixture), and launches the **same binary** with the selected source, explicit
browser profile, and active diagnostics. In one actual browser it verifies
the direct request does not affect Relay counters; the proxy request is observed
and uses the selected exit. When that exit refuses, there is no alternate source
or direct fallback, and direct traffic still works. Shutdown clears the
observation state and the provider quota remains unchanged.


The Rust suite also serves a controlled TLS endpoint on loopback. An in-memory
test-only trust anchor validates the actual request, header/body parsing,
atomic persistence and concurrent refresh. The normal production trust store
rejects that temporary issuer; no bypass switch is exposed. These tests use no
live customer account or external subscription service.
