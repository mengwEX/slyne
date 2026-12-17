# Exact-app WFP prototype (Windows; not a shipped capability)

This branch deliberately does not enable transparent mode, install a driver,
modify routes/proxy settings, or run an installer on a real desktop. Its
independent Rust tests and Windows SDK read-only probe have no driver dependency.

## Implemented primitives

- Rust policy: opt in by exact WFP application identity, exclusions take
  priority, unknown application stays direct, IPv4 TCP only. A UI may only
  claim selection is active after the current healthy backend session
  acknowledges the current revision.
- Windows SDK controller: checks the expected driver handshake, resolves
  selected paths into application identifiers with FwpmGetAppIdFromFileName0,
  and dynamically registers/replaces narrowly scoped ALE_CONNECT_REDIRECT_V4
  IPv4/TCP filters. Add/delete happens in one BFE transaction, and shutdown of
  the dynamic session removes its own objects. No persistent objects are
  removed or modified. Broker/core paths must be excluded by the owner service
  when generating the selected list.
- WinSock helper: validates the original IPv4 destination from a WFP redirect
  context and attaches OS-supplied opaque redirect records to a local SOCKS
  connection before negotiating IPv4 TCP CONNECT. Rejects plain connections
  without WFP metadata. This is a handshake helper, not an installed listener,
  service, splicer, or application proxy.

## Local forwarding simulation

On a development host, run the standalone fixture with Rust (no driver):

    rustc --edition=2024 --test test/wfp-loopback.rs -o wfp-loopback
    ./wfp-loopback

Windows CI also runs it. Synthetic executable identities are passed directly
to policy; they are not obtained from a live connection. The fixture sends
real bytes between independent direct, broker and mock SOCKS endpoints that
all bind only to IPv4 loopback. The declared remote IPv4 address is a
documentation address encoded in the SOCKS handshake, never contacted.
Checks cover exact identity with equal executable basenames, excluded and
unattributed traffic, routing of new TCP connections across revisions,
existing TCP sessions staying on their originally selected path, upstream
refusal without direct fallback, and independent direct UDP. The stall test holds
one SOCKS response with a synchronization gate while 24 concurrent direct
TCP requests, 16 direct UDP controls, and another proxied flow complete.
Its measured time is diagnostic only, not a CI threshold or a game benchmark. This is not
proof of Windows kernel redirect, real app attribution, UDP proxying or
literal game latency on production networking.

## Required before calling it operational

1. Compile the kernel half with current WDK and matching SDK/VS build tools:
   match the fixed callout GUID, register an ALE connect-redirect callback
   with FwpsCalloutRegister1 or newer, and use WFP's connection redirect
   handles and redirect-state guards. Implement IPv4 direct exclusions
   consistently before rewriting a connect; never accumulate redirect loops
   or inherit other redirects. Do not redirect reauthorization, preexisting
   flows, selected-process traffic to the proxy itself, or yet-unsupported
   families/transports. Use an audited sample adapter and avoid copied
   unaudited or unsupported callouts.
2. Implement the privileged, owner-scoped device ACL and lifetime-bound
   registration for the embedded broker. A query by the original process
   must acknowledge its known listener ownership and ABI; session teardown,
   lost readiness, or a failed revision must never be presented as live.
3. Implement the supervised listener and bounded TCP bidirectional splice,
   tie it to the owned Mihomo SOCKS endpoint, preserve other security filters,
   and verify connection record propagation on the actual outbound path.
   Use a distinct, least-privileged broker process or tightly scoped service;
   UI-facing commands are authenticated and never accept raw filter rules.
4. For retail Secure Boot Windows, acquire a Microsoft-signed kernel package
   via Partner Center and the relevant driver signing path. EV identity
   required for account setup/authorization; plain Authenticode on the user
   application is not kernel signing. Driver packaging/signing are separate
   from the Relay MSI. Start in a disposable Windows VM; never rely on
   test-signing flags, disabling HVCI/Secure Boot, or unsigned installation on
   the user's machine.

## Acceptance gate

Start two synthetic app fixtures **before** the broker. Keep one original
connection open across selecting/unselecting it by exact executable path.
Confirm old sockets aren't reclassified, selected new TCP/IPv4 flows traverse
the lab proxy only while selected, and different paths with the same basename
and unselected/game traffic never enter the broker, including UDP. Compare the
system proxy/default route snapshots before/after. Test driver removal, broker
failure, bad ownership, malformed context, multi-connection backpressure, and
atomic rollback (old selection still works after a rejected revision). Test
under Secure Boot/HVCI using the genuinely signed package. Do not claim
latency, UDP/QUIC, IPv6, or DNS coverage on basis of an SDK check.

The current scope leaves ordinary TCP/UDP port 53, system DNS, IPv6 and
UDP/QUIC direct. A browser using an already-open TCP/QUIC session may not be
affected by selection until it opens a new supported IPv4 TCP connection.
Mihomo TUN is separate: route DIRECT in TUN still enters the local TUN packet
path. Do not use it as fallback for exact transparent per-app control.

## Official references

- [Microsoft WFP connect redirection](https://learn.microsoft.com/en-us/windows-hardware/drivers/network/using-bind-or-connect-redirection)
- [Official Windows driver WFP sample](https://github.com/microsoft/Windows-driver-samples/tree/main/network/trans/WFPSampler)
- [Microsoft dynamic WFP sessions](https://learn.microsoft.com/en-us/windows/win32/api/fwpmtypes/ns-fwpmtypes-fwpm_session0)
- [Microsoft driver attestation and Secure Boot signing](https://learn.microsoft.com/en-us/windows-hardware/drivers/dashboard/code-signing-attestation)
