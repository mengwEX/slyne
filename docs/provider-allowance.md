# Provider-reported plan allowance

Slyne keeps provider accounting separate from measured proxy traffic. No provider is bundled.
`desktop sources` returns the last provider observation for each source independently.
There are two explicit ways to obtain it:

**Check with a provider now.** Add a source using `desktop source-import` with
`{"source_id":"work","label":"Work","source":"<direct HTTPS subscription URL>"}`,
or update an existing one using `desktop source-refresh` with
`{"source_id":"work","source":"<direct HTTPS subscription URL>"}`. Both read
one JSON object from stdin. Supply a real credential only by private stdin (not
as a command-line argument or a logged shell literal). One HTTPS request obtains
the nodes and, if supplied, the provider's plan fields from the same response.
Do not infer expiry or balance from the node names, DNS, or bytes seen on this machine.
No subscription URL/token, unrecognized header or request body is copied into
the public inventory. Node credentials needed for the connection are stored
only in its private source snapshot as before.

On a successful valid snapshot, absent, ambiguous, oversized, or unsupported
metadata becomes **unknown**, not zero and not yesterday's balance relabeled as current.
An invalid certificate, redirect, oversized/invalid node response, or interrupted
download leaves both previous snapshots untouched. A concurrent edit to this
source rejects its late download as `source_changed_during_refresh` instead of
overwriting it. Other sources are not locked behind the network. There are **no
background polls or stored links**: submit the address again, or have your own
credential manager pass it to stdin for another explicit check. This is not a
provider account login or a billing API integration.

**Import an off-line provider report.** `relay-rs --config /path/to/relay.toml
desktop source-allowance` accepts
`{"source_id":"work","metadata_file":"/absolute/path/to/provider-metadata.txt"}`.
A later *local node-only* import preserves that independent report; a successful
HTTPS response replaces it with the report/unknown state from that response.

Accepted inputs (up to 4 KiB):

- Plain local export with a single `Subscription-Userinfo: upload=1024; download=2048; total=8192; expire=2000000000` metadata header, where bytes and absolute Unix seconds come from the provider. No request URL, cookies, response body, or subscription credential is needed. Do not include other headers.
- A normalized JSON object with optional numeric `upload_bytes`, `download_bytes`, `total_bytes`, `remaining_bytes`, `expires_at_unix`, `resets_at_unix`. Omit unreported fields. Times must be nonzero valid Unix UTC seconds, not a duration. All counts are bytes, not estimates. Directly reported remaining is marked `reported`; otherwise Relay subtracts valid uploads plus downloads from provider-reported total only when all three are present and do not overflow. A missing expiry or remaining leaves the status partial; no supported fields yields unknown. Missing or nonsensical values are null, never guessed to be zero. An observed-at timestamp records the local observation time, not when the provider generated the report.

Only normalized numbers and the resulting state are retained for allowance; report paths, raw headers, unknown fields, and subscription addresses are not returned or stored. A readable unsupported/invalid export changes only that source's allowance to unknown; a file I/O/size error rejects the operation with the existing data unchanged. The server must provide the information; there is no invented expiry estimate.
