# Provider-reported plan allowance

Select a source already in the Relay list. An optional metadata export reports provider accounting, not network traffic tracked by Relay. No provider is bundled; this first adapter reads an explicitly chosen local file, never fetches a subscription address. Values are a snapshot from the provider report, not a live billing query or automatic update.

`relay-rs --config /path/to/relay.toml desktop source-allowance` reads one JSON stdin object: `{"source_id":"work","metadata_file":"/absolute/path/to/provider-metadata.txt"}`. `desktop sources` then returns the selected source's `allowance` alongside its existing nodes. Refreshing its nodes does not replace the independent plan snapshot.

Accepted inputs (up to 4 KiB):

- Plain local export with a single `Subscription-Userinfo: upload=1024; download=2048; total=8192; expire=2000000000` metadata header, where bytes and absolute Unix seconds come from the provider. No request URL, cookies, response body, or subscription credential is needed. Do not include other headers.
- A normalized JSON object with optional numeric `upload_bytes`, `download_bytes`, `total_bytes`, `remaining_bytes`, `expires_at_unix`, `resets_at_unix`. Omit unreported fields. Times must be nonzero valid Unix UTC seconds, not a duration. All counts are bytes, not estimates. Directly reported remaining is marked `reported`; otherwise Relay subtracts valid uploads plus downloads from provider-reported total only when all three are present and do not overflow. A missing expiry or remaining leaves the status partial; no supported fields yields unknown. Missing or nonsensical values are null, never guessed to be zero. An observed-at timestamp records the local import time, not when the provider generated the report.

Only normalized numbers and the resulting state are retained; file paths, headers, unknown fields, and credentials are not returned or stored. A readable unsupported/invalid export changes only that source's allowance to unknown; a file I/O/size error rejects the operation with the existing data unchanged. There is no automatic fetching, login, provider browsing or expiry estimate in this implementation.
