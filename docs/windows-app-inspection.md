# Windows: inspect one selected process without changing networking

This is a **development-branch CLI** feature. It is not a claim about what an installed preview or an unverified release can do.

## Agent / support workflow

1. Use a path the person has **already selected**, with its original spelling. On Windows, `relay-rs desktop apps` now also includes a `pids` array on each row. Treat these snapshot PIDs as hints. The existing inventory is a broader operation; if the caller already knows the PID, there is no need to enumerate anything.
2. Send one request on stdin to `relay-rs [--config PATH] desktop app-inspect`. For example (synthetic inputs):

   ```json
   {"path":"C:\\Apps\\Editor\\editor.exe","pid":1234}
   ```
3. A positive result contains `observation:"observed_exact_image"` and a 16-character hexadecimal `instance_token`. For a later check pass that token *with the same PID and path*. Do not convert it to a floating-point JSON number. A PID is not durable proof of identity.

`ok` means the inspection request completed, not that the application matched or is routed. All results have `backend:"unavailable"`, `applied_live:false` and `flow_observed:false`. Treat only `observed_exact_image` as evidence of the process match at that instant. Other outcomes distinguish not selected exactly, another image, stale instance, exited/unavailable process, another/unknown session, unresolved/nonlocal image, or unsupported OS. Unknown fields, a malformed token and malformed/relative/device/UNC paths are rejected. No raw process image path, arguments or identifiers for another application appear in the reply.

## What this measures

A non-elevated query checks the same local session and reads an OS-reported Win32 executable path and creation time from a **single process handle**, with a nonblocking liveness check before and after. It opens no sockets, creates no process, reads no process memory, does not resolve/unlink/open the caller's filesystem path, and does not write the settings. The only configuration read is the existing desktop settings file. No driver, WFP filter, service, system proxy, packet capture, global route or admin privilege is part of this operation.

The narrow comparison uses exact Win32 spelling and only recognizes local `\Device\HarddiskVolumeN\…` native image names. Alias, mapped/network device, unrecognized volume, or differently cased paths are intentionally not matched. The display/selection list no longer silently collapses case-distinct spellings; it is preferable to show an extra dormant entry rather than claim the wrong app. A process can exit just after the sample. The token guards against normal PID reuse; it is not a secret, a security principal, a proof of signer/file contents, or an identifier for a process tree. Shared helpers, brokers, application package families and a browser tab's hostname are **not attributed** by this check. The OS process that owns a connection can differ from the window the person selected.

In particular, Windows' WFP `ALE_APP_ID` is a lowercased full device path, not this process token. Multiple instances of one path, a file replaced in place, and distinct case-sensitive names that fold to one WFP identity require separate policy decisions. Never promote this observation into a filter, proof of live routing, proxy success or a game-performance assertion.

## Local native acceptance

```text
cargo test --locked --offline --test desktop_cli running_app_inspection_is_read_only_and_instance_scoped -- --exact
```

The Windows-only test starts two copies of the CLI **before** selecting one, each under a different local directory but sharing a basename. Both are deliberately idle, waiting on stdin; the test addresses only its own two PIDs. It checks the positive path/instance, repeated proof, stale token, a different process with the same basename, an unsaved path and case-only alias, malformed input, process exit, unchanged configuration bytes and absence of live flow assertions. No traffic is generated or measured. Setting `TEMP`/`TMP` to a test workspace contains both synthetic copies. On a non-Windows host this test is not executed.

On 2026-12-17 UTC this exact test passed natively on x64 Windows using the pinned offline Rust 1.100.1/MSVC toolchain in a separate ordinary-user build folder. The two input/namespace unit tests and one synthetic-list grouping test also passed (4 targeted tests, 0 failed). No system-wide inventory, game, subscription, external destination, proxy listener or live routing was tested. The installed desktop remained untouched.

## What would be needed for real routing

Microsoft's built-in, signed query APIs are sufficient for this **read-only** feature. Windows' app-scoped VPN profiles require a compatible VPN connection/profile; their traffic filters do not turn an arbitrary local proxy or its subscriptions into a VPN. A generic layer-three tunnel alone is not evidence of exact app isolation. No third-party driver has been approved, installed or bundled here.

A true Windows per-app backend would need validated attribution and exclusions, a supported and authorized transport/driver implementation, lifecycle and fallback tests, and real traffic measurements. Use a separate authorized Windows test machine with the intended Secure Boot/HVCI configuration and independently observed selected/unselected sockets before considering rollout. For a custom retail kernel driver, assess the applicable Microsoft Hardware Compatibility Program/HLK and signing/submission requirements with the publisher. Microsoft describes attestation as a testing route, not WHCP certification; an MSI signature is not a production kernel signature. Do not enable test mode or relax protections on a user's everyday machine. Only a subsequently authorized performance test can say anything about game frame time, latency, jitter or loss.

Microsoft references: [process image lookup](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-queryfullprocessimagenamew), [creation time](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getprocesstimes), [zero-time process wait](https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-waitforsingleobject), [filtering condition identifiers](https://learn.microsoft.com/en-us/windows/win32/fwp/filtering-condition-identifiers-), [app-triggered VPN profiles](https://learn.microsoft.com/en-us/windows/access-protection/vpn/vpn-auto-trigger-profile), [driver signing options](https://learn.microsoft.com/en-us/windows-hardware/drivers/dashboard/driver-signing-offerings).
