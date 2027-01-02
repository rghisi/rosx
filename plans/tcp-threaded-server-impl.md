# TCP threaded server — implementation evidence log

Parent document: `plans/tcp-threaded-server.md`. Base: `main@3219e64`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0 found both prerequisites already landed on `origin/main@0100214c`: the event-loop server and `usrlib::sync` are present. Static `Mutex::new` and `Condvar::new` are already used by `apps/syncprb` (and the allocator uses a static mutex), so no prerequisite or constructor change was needed.
- M0 reused the existing host pins for foreign-owner requests, the swallowed `Accept`, and the held-connection lease. No production code changed in this milestone.
- M1 wire: the maintainer approval recorded in the plan and PR covers `Share`/`Adopt` and the `protocol/tcp` wire change. The new tags are `0x08`, `0x09` and `0x18`; frames remain 60 bytes, no error code or `system`/kernel interface changes, and no new `unsafe`. `protocol/tcp` continues to hold numbers and layouts only. Until the client milestone, existing client and event APIs classify `Shared` as an unexpected protocol reply.
- M1 daemon: `Core` owns connection identity, ticket validation and the ownership change; `Server` owns per-channel pending requests. `Adopt` does not rewrite `listener_origin`, so the existing lease rule remains in `Core::listener_held`. The temporary wire-only dispatch fallback was removed when the real routes landed; the final match is exhaustive.
- M1 accepted behavior: `Share` leaves a pending send/receive intact. A successful `Adopt` completes those old requests with `Closed(Local)` before the new owner's `Ack`. This preserves one request/one reply and prevents two channels from consuming the same connection; the behaviour is pinned by `share_allows_a_pending_request_and_adopt_answers_it_on_the_old_channel`. The maintainer accepted this behavior for review comment `5119597982`; the plan and PR description now state it explicitly.
- M1 cost: ticket lookup and update are O(1) in the 32-slot connection table. `Share`/`Adopt` additionally walk the owner states and the old owner's pending vectors, so the bound is O(owners + pending requests for that connection); neither allocates. The footprint change is one `Option<u32>` ticket field per `Connection` and one `u32` ticket counter in `Core`; the existing stack-size tests and the x86_32 ISA gate pass, with no new `unsafe` or 486 feature.
- M1 commit: `6d6e49cedfb5ef0ec26b681b8afcabf86b628790`.
- M2 client: `Tcp` owns a bounded (32-entry) reply queue and per-connection pending read/write state. `share` consumes the stream without closing it and marks the old channel's connection retired; `adopt` borrows the caller's `Tcp`; `write_timeout` uses one deadline per operation and retains outgoing objects with `send_holding` until their reply or purge. Close/abort/drop releases queued data and pending write objects, while replies for other connections remain queued. There is no new wire format, dependency or `unsafe`; existing stream lifetimes are preserved.
- M2 cost: reply matching is O(queue length), with the queue capped at 32 and one pending read and one pending write per connection. Timeout waits use a single deadline rather than restarting the limit for unrelated replies. Purging is O(queued replies + pending writes for that connection); queue growth allocates only up to the 32-entry bound, and outgoing objects use the existing IPC storage.
- M3 app name: the maintainer approved `poolhttp` because the FAT boot disk enforces an eight-byte app stem and `poolhttpd` is nine bytes. The plan, command, tests and documentation use `poolhttp`; FAT behavior is unchanged.
- M2 was committed and pushed before M3 to keep the client change independently reviewable; M3 is its first caller, a sequencing deviation from the plan's 'push M2 with M3' wording.
- M3 commit: `30780a79f260be7f659b7a70585f72ce24347685`.
- M4 load driver: `ROSX_LOAD_SERVER=poolhttp` selects the new app and `ROSX_LOAD_WORKERS` supplies its worker count (default 8, validated 1–24); the other servers retain their existing commands. The comparison uses the same seven ignored `tcp_load` cases and `ROSX_LOAD_REQUESTS=64` as the #263 comparison, on x86_64 with explicit TCG and three runs per server/configuration. The results document is committed separately after the measurements; no production app, dependency or wire change is involved.
- M3 ownership: the main thread alone accepts and shares connections. A mutex-protected FIFO holds `(conn, ticket)` handoffs, and each spawned worker owns its own `Tcp` and `Vfs` channels for its lifetime. Workers adopt, serve, close or abort, then return to the queue; no channel is shared between threads.
- M3 deadlines and cleanup: a worker uses one five-second deadline for the complete HTTP head and a 30-second timeout for each response write chunk. A head timeout or write timeout aborts the stream; a successful response closes it. Stop notification wakes idle workers, and fatal startup/accept paths join spawned workers before closing the listener.
- M3 invariants: `apps/poolhttp/src/main.rs` keeps L4 and HTTP policy in the app, uses the existing protocol clients rather than adding a lower-layer concrete implementation, and answers `help` before connecting or binding. The queue has one producer and multiple consumers protected by `Mutex`/`Condvar`; the only shared entries are opaque connection/ticket values. No `system` wire layout, `protocol/*` wire format, dependency, `unsafe` or 486 feature is added. The approved `APP_DIRECTORIES` row and app roster are the only registration changes.
- Review 6587299063 design review: `poolhttp::share_should_continue` is the only continue/stop route after a failed `Share`; `main` owns printing and shutdown. The existing downward `tcp-protocol` dependency is now used by the library as well as the binary; no new crate arrow, third-party dependency, `system`/`protocol/*` ABI or wire change, `unsafe`, help-spec change, or roster change. The predicate is O(1), allocates nothing, and leaves the 486 feature floor unchanged. Host tests pin every error variant; QEMU reset coverage is not cited as proof of that classification.
- Review 6587299063 design-review answers: (1) the implementation log now distinguishes the host classification proof from the QEMU regression run; (2) the helper names the existing `TcpClientError` value type, not a lower-layer implementation, and adds no trait or fixture; (3) no create/release path changed; (4) the predicate is O(1) with no allocation; (5) no `system` or `protocol/*` wire changed; (6) M4 measurements remain tied to `7dc1ae00`; (7) the x86_32 cost is one match and the existing dependency's scope, with no feature-floor change. No QEMU suite is claimed for this refactor.
- V client fix: `ReceiveKind::Connect` must accept `Reply::Closed`, because `tcpd` reports an active-open RST as `Closed(Refused)`, not `Err`; the old client mapped that reply through `outcome`, and the M2 matcher left the connect pending. `TcpStream::connect` owns a fresh `Tcp` channel, so accepting the terminal reply cannot consume another connection's queued reply. The regression test pins `Closed(Refused) -> TcpClientError::Refused`; no wire bytes, dependency, `unsafe` or 486 feature change is involved, and the x86_32 cost is one match arm.
- V design-review answers: the client still names no lower-layer concrete implementation and adds no dependency; `tcpd` remains the L4 authority and the fresh connect channel prevents a foreign release route; reply matching remains a bounded queue scan with no new allocation; no `system` or `protocol/*` wire bytes changed, so the previously approved handoff wire is untouched; the M4 measurements remain tied to `7dc1ae00` and are not reused as evidence for this later fix; the x86_32 footprint/instruction cost is only the additional match arm and its host test, with no feature-floor change. The targeted QEMU proof passed on `3368146f`, and the final full verification passed on clean head `3acee85b36c3`; this docs-only record follows that verified head.
- `cargo test -p tcp-protocol connect_accepts_a_closed_refusal_on_its_fresh_channel` failed before the matcher fix with `a refused active open must answer the connect`, then passed after it. `cargo test -p tcp-protocol` passed all 46 tests. `m2-refusal-fix-check` passed `cargo xtask check` on head `f65cb410c417` in 52 s with `DIRTY-TREE` for the client, test and evidence edits; the exact staged rerun `m2-refusal-fix-check-final` also passed in 42 s.

## Milestones

### M0 — pin the behaviour

No source edits were needed. The existing `tcpd` tests already pin the three behaviours, and the prerequisite apps provide compile-time static-constructor coverage.

- `cargo test -p tcpd -- --test-threads=1` → 104 passed, 0 failed. This includes `a_foreign_connection_answers_bad_connection`, `a_resent_accept_is_swallowed_and_the_next_connection_waits_for_a_real_one`, and `a_held_connection_keeps_the_lease_alive`.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check-retry cargo xtask check` → `PASS`, exit 0, head `761497c23342`, 105 seconds. The first `m0-check` attempt failed with `No space left on device`; after removing only generated `target/rosx-user`, the retry passed. The gate compiled `apps/syncprb`, whose statics use both `Mutex::new` and `Condvar::new`.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-build-x86_64 cargo xtask build x86_64` → `PASS`, exit 0, 52 seconds; the x86_32 build (`m0-build-x86_32`) also passed, exit 0, 3 seconds. These supplied the real kernels and boot artifacts for the integration runs.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-tcp-x86_64 env ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/glowing-comet/target/rosx/release/rosx cargo test -p tests-integration --test tcp_slirp --test tcp_listen --test tcp_http -- --test-threads=1` → `PASS`, exit 0, 234 seconds; four tests passed (`tcp_http` two, `tcp_listen` one, `tcp_slirp` one).
- The same command with `ROSX_ARCH=x86_32` and `ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/glowing-comet/target/rosx-i486/release/rosx-x86_32` (suite `m0-tcp-x86_32`) → `PASS`, exit 0, 231 seconds; the same four tests passed.

What it proves: the unchanged base already has both prerequisites, static synchronization constructors compile in the real app, and the required TCP behaviour is pinned on both x86 architectures.

### M1 — `Share` and `Adopt` in `tcpd` and the wire

- Wire commit `ff4a4bdeddf368ca085a3980778c077b87a31319` added the approved tags, layouts, round-trip/dirty-tail/mutation tests and the network wire documentation. `cargo test -p tcp-protocol` passed 38 tests; its full `cargo xtask check` passed after the temporary defensive dispatch fallback described in the friction log.
- Daemon edits: `connection.rs` stores the ticket; `core.rs` allocates/validates tickets and changes ownership without touching the listener origin; `server.rs` routes `Share`/`Adopt`, clears handed marks and completes old pending requests; `main.rs` dispatches both requests. `network-and-ip.md` records the resulting contract.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-server-tcpd cargo test -p tcpd -- --test-threads=1` → `PASS`, exit 0, 110 tests passed. The six new tests cover owner/ticket validation, replacement and reuse, pending requests, the next `Accept`, lease retention after adoption, and sharer/adopter death.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-server-protocol cargo test -p tcp-protocol` → `PASS`, exit 0, 38 tests passed.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-server-check-retry cargo xtask check` → `PASS`, exit 0, head `ff4a4bde`, 74 seconds, `DIRTY-TREE` for the milestone edits. The first `m1-server-check` rejected the now-unreachable temporary fallback; removing it fixed the cause. A final rerun after the log edit (`m1-server-check-final`) also passed, exit 0, 49 seconds, `DIRTY-TREE`.

Design-review answers: the document claims match the code and pinned layouts; no new lower-layer concrete type or dependency was introduced; owner/ticket checks and current-owner `fail_owner` routes prevent wrong-owner release, with tests breaking each convention; the create/release cost is the bounded walk stated above; the only wire addition is the approved `Share`/`Adopt`/`Shared` layout, with 60-byte frames and no new error code; no old performance number is reused as a new measurement; and the x86_32 cost is the field-only footprint above, with `check-isa` green. No QEMU integration suite was run for M1; the required M1 gates are host tests and `cargo xtask check`.

### M2 — the blocking client

- `protocol/tcp/src/client.rs` adds `TcpStream::share`, `Tcp::adopt` and `TcpStream::write_timeout`, plus the channel-owned reply/pending-operation state and cleanup paths. `network-and-ip.md` records the API and ownership behavior.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-tcpd cargo test -p tcpd -- --test-threads=1` → `PASS`, exit 0, 110 tests passed; the M1 daemon remains green.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-protocol-last cargo test -p tcp-protocol` → `PASS`, exit 0, 45 tests passed. New host tests cover sequential-connection reply isolation, pending requests across a timeout, old-error versus handoff-reply ordering, per-connection purge, write chunking and drain completion.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check-last cargo xtask check` → `PASS`, exit 0, head `6d6e49ce`, 57 seconds, `DIRTY-TREE` for the milestone edits.

Design-review answers: the client contract is documented in `network-and-ip.md`; no lower-layer concrete type, dependency or wire layout was added; connection-specific queue entries and current-owner purge routes prevent cross-connection release, with pure state tests breaking the convention; queue matching is O(32) at most and purge is linear in the entries for one connection; the only protocol change is the M1-approved handoff API, with no new wire bytes; no old performance figure is reused; and the x86_32 cost is bounded queue/state storage plus the existing IPC object operations, with `check-isa` green. No live client or QEMU integration run was performed in M2; the plan explicitly leaves the first caller to M3.

### M3 — `poolhttp`

- Added `apps/poolhttp` with a fixed worker pool, per-worker `Tcp`/`Vfs` channels, a mutex/condvar handoff FIFO, HTTP routes matching `httpd`, whole-head and write deadlines, and shutdown/join cleanup. Registered the eight-character app in the workspace, `USER_APPS`, `APP_DIRECTORIES`, dependency rules and the design-review map; updated the pinned 57-app taxonomy tests. Deleted `docs/todo/tcp-channel-per-connection.md`.
- `cargo test -p poolhttp` → 2 passed (FIFO order and empty queue). `cargo test -p system` → 139 passed. `cargo test -p xtask` → 161 passed. `cargo test -p tests-integration --test tcp_http --no-run` compiled after removing one unused local found by the first compile.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-initial-check cargo xtask check` → `PASS`, exit 0, head `320495e8`, 119 seconds, `DIRTY-TREE` for the milestone edits.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-final-check cargo xtask check` → `PASS`, exit 0, head `320495e8`, 52 seconds, `DIRTY-TREE`; this includes the `help::usage_error` correction for invalid arguments and the staged new app files.
- x86_64: `m3-tcp-http-x86_64` → `PASS`, exit 0, 242 seconds; 3 `tcp_http` tests passed, including `poolhttp_serves_concurrently_and_cleans_up`. `m3-listen-rom-x86_64` → `PASS`, exit 0, 56 seconds; `tcp_listen` and `rom_release` each passed. `m3-boot-test-x86_64` → `PASS`, exit 0, 30 seconds.
- x86_64-mmu: `m3-tcp-http-x86_64-mmu` → `PASS`, exit 0, 243 seconds; 3 `tcp_http` tests passed. `m3-listen-rom-x86_64-mmu` → `PASS`, exit 0, 58 seconds; `tcp_listen` and `rom_release` each passed. `m3-boot-test-x86_64-mmu` → `PASS`, exit 0, 30 seconds.
- x86_32: `m3-tcp-http-x86_32` → `PASS`, exit 0, 317 seconds; 3 `tcp_http` tests passed. `m3-listen-rom-x86_32` → `PASS`, exit 0, 56 seconds; `tcp_listen` and `rom_release` each passed. `m3-boot-test-x86_32` → `PASS`, exit 0, 30 seconds.
- The new integration case uses two workers and proves the required route responses, silent-connection isolation, eight concurrent complete bodies, head-deadline close, Ctrl-C process cleanup, immediate `PortInUse`, and rebinding after the lease. The x86_32 build and `check-isa` pass with no new `unsafe` or feature-floor change.

Design-review answers: the architecture document now names the pool, its channel ownership, deadlines and the exact integration proof; the app uses the existing protocol client types and adds no lower-layer implementation or dependency; the main thread is the only accept/share producer, workers are the only adopt/close/abort consumers, and shutdown wakes and joins the workers; enqueue is O(1) amortized and dequeue is O(1), with at most 32 live `tcpd` connections and allocation only in the queue's existing IPC-independent storage; no `system` or `protocol/*` wire bytes were added in M3, and the approved roster row is the only shared-layout-adjacent registration change; no old performance number is reused; the x86_32 cost is the worker stacks/channels plus the queue and the already pinned app ELF, with the 486 build and ISA gate green. No M4 load comparison or final `verify` has been run yet.

### M4 — load comparison

- Measurement head for every run: `7dc1ae001b839ec599b79e8984476106c8aa7aba`; the M3 commit is `30780a79f260be7f659b7a70585f72ce24347685`. The driver-only commit is the parent of the results commit. `m4-driver-check` passed `cargo xtask check` (exit 0, 45 seconds), and `m4-build-x86_64` passed the x86_64 build (exit 0, 2 seconds).
- `m4-results-check` passed `cargo xtask check` (exit 0, 44 seconds, `DIRTY-TREE` for the results edits); the final staged rerun `m4-results-check-final` also passed (exit 0, 42 seconds).
- All runs used x86_64, explicit TCG, `ROSX_LOAD_REQUESTS=64`, the seven ignored `tcp_load` cases, and ApacheBench. `httpd` and `evhttpd` had no worker variable; pooled runs used `ROSX_LOAD_WORKERS=8` or `24`. The full commands and all latency/failure/memory tables are in `plans/tcp-threaded-server-results.md`.
- Run verdicts (all exit 0, clean tree, seven tests passed):

| Suite | Seconds |
|---|---:|
| `m4-httpd-r1` | 736.04 |
| `m4-httpd-r2` | 706.28 |
| `m4-httpd-r3` | 712.47 |
| `m4-evhttpd-r1` | 652.85 |
| `m4-evhttpd-r2` | 634.10 |
| `m4-evhttpd-r3` | 641.84 |
| `m4-poolhttp-w8-r1` | 654.33 |
| `m4-poolhttp-w8-r2` | 639.67 |
| `m4-poolhttp-w8-r3` | 698.26 |
| `m4-poolhttp-w24-r1` | 690.90 |
| `m4-poolhttp-w24-r2` | 635.65 |
| `m4-poolhttp-w24-r3` | 702.05 |

- Throughput values below are median req/s `[minimum–maximum]` over the three runs; `1/3` marks missing summaries. The complete failed-request and p50/p99 tables are in the results document.

| Case | httpd | evhttpd | poolhttp 8 | poolhttp 24 |
|---|---:|---:|---:|---:|
| limit / c=1 | 13.64 [13.32–13.65] | 31.30 [30.07–31.78] | 32.22 [32.19–32.43] | 32.31 [32.01–35.56] |
| limit /file c=1 | 5.92 [5.79–5.97] | 7.45 [7.20–7.45] | 7.44 [7.19–7.46] | 7.29 [7.23–7.46] |
| limit / c=8 | 134.10 [99.54–156.77] | 176.45 [169.72–187.16] | 170.09 [165.30–181.33] | 173.60 [162.54–176.61] |
| limit /file c=8 | 7.43 [7.09–7.71] | 4.44 [4.00–4.79] | 4.26 [3.94–4.29] | 4.12 [3.69–4.48] |
| matrix / c=1 | 13.82 [13.58–13.98] | 31.69 [25.32–33.80] | 33.51 [31.06–33.87] | 33.90 [32.95–34.09] |
| matrix /file c=1 | 5.83 [5.66–5.87] | 7.49 [7.07–7.49] | 7.49 [7.08–7.50] | 7.42 [7.24–7.48] |
| matrix / c=4 | 61.90 [58.54–74.74] | 101.90 [71.45–155.11] | 62.67 [55.55–166.71] | 67.82 [62.02–133.18] |
| matrix /file c=4 | 7.52 [7.29–7.74] | 4.98 [4.73–7.31] | 7.11 [6.80–7.14] | 5.79 [5.68–7.39] |
| matrix / c=8 | 154.60 [52.88–162.07] | 194.14 [191.36–197.18] | 180.87 [176.64–181.15] | 181.68 [178.50–183.43] |
| matrix /file c=8 | 7.44 [7.27–7.70] | 4.68 [3.41–4.97] | 5.21 [5.05–5.40] | 5.47 [5.04–5.48] |
| matrix / c=16 | 8.77 [8.41–10.94] | 10.81 [10.66–10.90] | 10.80 [10.19–59.50] | 10.66 [10.10–10.81] |
| matrix /file c=16 | 6.43 [4.81–7.14] | 5.24 [4.62–6.07] | 5.00 [3.02–5.30] | 5.49 [5.24–5.68] |
| matrix / c=32 | 3.26 [3.24–3.28] | 10.33 [9.78–10.33] | 9.85 [5.79–10.35] | 10.33 [10.33–10.72] |
| matrix /file c=32 | 3.22 [1.99–3.22] | 4.88 [3.23–5.36] | 3.36 [3.30–3.43] | 6.25 [6.25–6.25] (1/3) |
| matrix / c=64 | 2.01 [1.50–2.01] | 2.13 [2.13–2.15] | 2.12 [2.12–2.15] | 2.13 [2.12–2.13] |
| matrix /file c=64 | 1.44 [1.17–1.47] | 1.82 [1.78–1.88] | 1.97 [1.96–2.05] | 1.91 [1.89–1.92] |
| stall / c=1 K=1 | 14.22 [14.01–14.22] | 33.81 [32.75–35.50] | 32.83 [32.55–35.05] | 35.31 [33.79–35.48] |
| stall / c=1 K=4 | 8.10 [8.04–8.11] | 35.88 [34.76–36.02] | 36.01 [33.90–36.12] | 36.02 [36.01–36.24] |
| stall / c=1 K=16 | 1.40 [1.40–1.57] | 33.59 [33.44–36.10] | 16.27 [16.04–36.30] | 34.80 [33.54–35.99] |
| mixed root req/s | 6.88 [6.69–6.97] | 19.73 [19.65–19.86] | 18.80 [18.06–19.47] | 18.50 [18.22–19.68] |
| file-loop req/s | 6.84 [6.71–6.98] | 6.21 [6.20–6.24] | 5.97 [5.69–6.09] | 5.84 [5.63–5.86] |
| file-loop p50 ms | 134.60 [134.00–135.00] | 152.50 [151.50–153.40] | 154.40 [151.30–154.60] | 157.60 [156.80–161.90] |
| file-loop p99 ms | 242.20 [235.70–251.30] | 276.90 [263.30–277.80] | 280.10 [248.60–284.90] | 259.80 [255.20–295.20] |
| half-close elapsed s | 2.13 [2.08–2.15] | 0.53 [0.52–0.53] | 0.53 [0.43–0.53] | 0.52 [0.52–0.53] |
| idle free KiB | 127003.00 [127003.00–127003.00] | 126986.00 [126986.00–126986.00] | 126483.00 [126483.00–126483.00] | 125447.00 [125447.00–125447.00] |
| held free KiB | 126930.00 [126930.00–126930.00] | 126938.00 [126938.00–126938.00] | 126435.00 [126435.00–126435.00] | 125399.00 [125399.00–125399.00] |
| memory delta KiB | 73.00 [73.00–73.00] | 48.00 [48.00–48.00] | 48.00 [48.00–48.00] | 48.00 [48.00–48.00] |

- Diagnostics: 60 scanned cells per configuration (240 total), with zero `segment ... not sent` and zero `Congested` lines and no missing scans. All 40 half-close requests answered 200 with zero timeouts/failures; all file bodies were byte-identical to the host `cat` ELF.
- Missing summaries: `m4-poolhttp-w24-r1` and `m4-poolhttp-w24-r3`, matrix `-c 32 /file`, timed out after 70.3 s and 72.7 s respectively. That cell has `1/3 summaries` and an `n/a` delta; the other 238 cells have summaries.
- Design-review answers: the results document matches the parsed logs and names the measurement head, host, architecture and acceleration; the driver names only existing server commands and adds no lower-layer type or dependency; server selection and worker-count validation are test-only; queue/connection ownership is unchanged from M3; no `system` or `protocol/*` wire bytes were added; the x86_64 measurement has no x86_32 performance claim, while the M3 x86_32 build/ISA gate remains green. Final `verify` has not run yet.

Benchmark warnings (the same lines are in the results document and PR description):

WARNING: threshold exceeded: Limit probe / `-c 1` evhttpd, x86_64, +129.5% (limit 5%)
WARNING: threshold exceeded: Limit probe / `-c 1` poolhttp-w8, x86_64, +136.2% (limit 5%)
WARNING: threshold exceeded: Limit probe / `-c 1` poolhttp-w24, x86_64, +136.9% (limit 5%)
WARNING: threshold exceeded: Limit probe /file `-c 1` evhttpd, x86_64, +25.8% (limit 5%)
WARNING: threshold exceeded: Limit probe /file `-c 1` poolhttp-w8, x86_64, +25.7% (limit 5%)
WARNING: threshold exceeded: Limit probe /file `-c 1` poolhttp-w24, x86_64, +23.1% (limit 5%)
WARNING: threshold exceeded: Limit probe / `-c 8` evhttpd, x86_64, +31.6% (limit 5%)
WARNING: threshold exceeded: Limit probe / `-c 8` poolhttp-w8, x86_64, +26.8% (limit 5%)
WARNING: threshold exceeded: Limit probe / `-c 8` poolhttp-w24, x86_64, +29.5% (limit 5%)
WARNING: threshold exceeded: Limit probe /file `-c 8` evhttpd, x86_64, -40.2% (limit 5%)
WARNING: threshold exceeded: Limit probe /file `-c 8` poolhttp-w8, x86_64, -42.7% (limit 5%)
WARNING: threshold exceeded: Limit probe /file `-c 8` poolhttp-w24, x86_64, -44.5% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 1` evhttpd, x86_64, +129.3% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 1` poolhttp-w8, x86_64, +142.5% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 1` poolhttp-w24, x86_64, +145.3% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 1` evhttpd, x86_64, +28.5% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 1` poolhttp-w8, x86_64, +28.5% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 1` poolhttp-w24, x86_64, +27.3% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 4` evhttpd, x86_64, +64.6% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 4` poolhttp-w24, x86_64, +9.6% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 4` evhttpd, x86_64, -33.8% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 4` poolhttp-w8, x86_64, -5.5% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 4` poolhttp-w24, x86_64, -23.0% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 8` evhttpd, x86_64, +25.6% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 8` poolhttp-w8, x86_64, +17.0% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 8` poolhttp-w24, x86_64, +17.5% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 8` evhttpd, x86_64, -37.1% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 8` poolhttp-w8, x86_64, -30.0% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 8` poolhttp-w24, x86_64, -26.5% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 16` evhttpd, x86_64, +23.3% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 16` poolhttp-w8, x86_64, +23.1% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 16` poolhttp-w24, x86_64, +21.6% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 16` evhttpd, x86_64, -18.5% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 16` poolhttp-w8, x86_64, -22.2% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 16` poolhttp-w24, x86_64, -14.6% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 32` evhttpd, x86_64, +216.9% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 32` poolhttp-w8, x86_64, +202.1% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 32` poolhttp-w24, x86_64, +216.9% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 32` evhttpd, x86_64, +51.6% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 64` evhttpd, x86_64, +6.0% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 64` poolhttp-w8, x86_64, +5.5% (limit 5%)
WARNING: threshold exceeded: Matrix / `-c 64` poolhttp-w24, x86_64, +6.0% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 64` evhttpd, x86_64, +26.4% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 64` poolhttp-w8, x86_64, +36.8% (limit 5%)
WARNING: threshold exceeded: Matrix /file `-c 64` poolhttp-w24, x86_64, +32.6% (limit 5%)
WARNING: threshold exceeded: Stall K=1 evhttpd, x86_64, +137.8% (limit 5%)
WARNING: threshold exceeded: Stall K=1 poolhttp-w8, x86_64, +130.9% (limit 5%)
WARNING: threshold exceeded: Stall K=1 poolhttp-w24, x86_64, +148.3% (limit 5%)
WARNING: threshold exceeded: Stall K=4 evhttpd, x86_64, +343.0% (limit 5%)
WARNING: threshold exceeded: Stall K=4 poolhttp-w8, x86_64, +344.6% (limit 5%)
WARNING: threshold exceeded: Stall K=4 poolhttp-w24, x86_64, +344.7% (limit 5%)
WARNING: threshold exceeded: Stall K=16 evhttpd, x86_64, +2299.3% (limit 5%)
WARNING: threshold exceeded: Stall K=16 poolhttp-w8, x86_64, +1062.1% (limit 5%)
WARNING: threshold exceeded: Stall K=16 poolhttp-w24, x86_64, +2385.7% (limit 5%)
WARNING: threshold exceeded: mixed root `ab` req/s evhttpd, x86_64, +186.8% (limit 5%)
WARNING: threshold exceeded: mixed root `ab` req/s poolhttp-w8, x86_64, +173.3% (limit 5%)
WARNING: threshold exceeded: mixed root `ab` req/s poolhttp-w24, x86_64, +168.9% (limit 5%)
WARNING: threshold exceeded: mixed file-loop req/s evhttpd, x86_64, -9.2% (limit 5%)
WARNING: threshold exceeded: mixed file-loop req/s poolhttp-w8, x86_64, -12.7% (limit 5%)
WARNING: threshold exceeded: mixed file-loop req/s poolhttp-w24, x86_64, -14.6% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p50 ms evhttpd, x86_64, +13.3% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p50 ms poolhttp-w8, x86_64, +14.7% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p50 ms poolhttp-w24, x86_64, +17.1% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p99 ms evhttpd, x86_64, +14.3% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p99 ms poolhttp-w8, x86_64, +15.6% (limit 5%)
WARNING: threshold exceeded: mixed file-loop p99 ms poolhttp-w24, x86_64, +7.3% (limit 5%)
WARNING: threshold exceeded: other 40 half-close requests, elapsed s evhttpd, x86_64, -75.3% (limit 5%)
WARNING: threshold exceeded: other 40 half-close requests, elapsed s poolhttp-w8, x86_64, -75.3% (limit 5%)
WARNING: threshold exceeded: other 40 half-close requests, elapsed s poolhttp-w24, x86_64, -75.3% (limit 5%)
WARNING: threshold exceeded: other Free-memory delta with 4 held connections, KiB evhttpd, x86_64, -34.2% (limit 5%)
WARNING: threshold exceeded: other Free-memory delta with 4 held connections, KiB poolhttp-w8, x86_64, -34.2% (limit 5%)
WARNING: threshold exceeded: other Free-memory delta with 4 held connections, KiB poolhttp-w24, x86_64, -34.2% (limit 5%)

## V — merge evidence

- `v-final-head-check` on clean head `3368146f5a62`: **PASS exit=0, 56 s** (`cargo xtask check`).
- `v-fix-build-x86_64` on `3368146f5a62`: **PASS exit=0, 1 s**. `v-fix-tcp-slirp-after-client-fix` on the same head: **PASS exit=0, 43 s**; the real guest test `tcp_crosses_slirp_to_the_host` passed in 42.02 s, including the refused-connection probe. This proves the M2 `Closed(Refused)` fix on the real x86_64 path.
- Before the final pass, full verification was attempted on code head `3368146f5a62`, but no complete PASS was obtained. The earlier head `41857bddd4b2` had `v-final` **FAIL exit=101, 258 s** in `fat_partition_flow` (its isolated rerun passed in 10 s) and `v-final-r2` **FAIL exit=101, 666 s** in `tcp_slirp`; the latter isolated rerun also failed, exposing the M2 matcher regression fixed by `3368146f`. The prompt wait in `f65cb410` improved synchronization but was not the root-cause fix.
- On `3368146f5a62`, `v-final-clean` **FAIL exit=101, 974 s** in `iso_flow` (`mkdir /cd` returned `Vfs(ServerResource)`); isolated `v-final-clean-rerun-iso_flow-x86_64` **PASS exit=0, 11 s**. `v-final-clean-r2` **FAIL exit=101, 204 s** in `ata_write` (`Ata(Busy)`); isolated `v-final-clean-r2-rerun-ata_write-x86_64` **PASS exit=0, 3 s**. `v-final-clean-r3` **FAIL exit=101, 982 s** in `disk_boot` on x86_64-mmu (`Vfs(ServerResource)`); isolated `v-final-clean-r3-rerun-disk_boot-x86_64-mmu` **PASS exit=0, 9 s**. `v-final-clean-r4` **FAIL exit=101, 363 s** in `ipc_bugs` (`Vfs(ServerResource)`); isolated `v-final-clean-r4-rerun-ipc_bugs-x86_64` **PASS exit=0, 57 s**, with all 12 tests passing.
- `v-final-clean-r5` on clean head `3acee85b36c32dc87ebc071bbdec62f4925eb399`: **PASS exit=0, 3253 s** (`cargo xtask verify`). The log covers the gate, builds and integration on x86_64, x86_64-mmu, x86_32, riscv64, riscv32 and psx, followed by `boot-test: 26 checkpoints, 0 failures, 0 skipped` and `verify: gate, build, integration on every arch, and boot-test all green`. This was the merge-evidence PASS for the pre-review head; the commit recording it was docs-only and followed the verified head. The earlier isolated retries remain historical evidence, not substitutes for this complete run.
- `review-final-verify` on clean head `50b6d1993ffce11ca96b69935d77ab46af83b685`: **PASS exit=0, 996 s** (`cargo xtask verify`). The current command ran the gate and integration on x86_64 and x86_64-mmu; x86_32, riscv64, riscv32, psx and boot-test are explicitly left to CI. `review-code-check` passed in 54 s. `review-tcp-http-final` passed all 3 tests in 121 s on clean head `87a458ec611c` as general HTTP regression coverage, not as proof that a reset produced a `Share` error; `review-ipc-bugs-riscv64` passed all 12 tests in 6 s on the same head. CI run `53223955275` on `87a458ec` initially had a riscv64 `ipc_bugs` prompt-timeout failure; the authorized retry job `164828094393` passed, and the run finished with conclusion `success` and all check runs successful. The local `review-ipc-bugs-riscv64` target also passed all 12 tests in 6 s. The docs-only commit recording these verdicts follows the verified head.

## Review 6586838084

- `5119597967`: fixed in `3f869d3f`. `poolhttp` continues after a per-connection `Share` error and stops on `Transport`; `review-tcp-http-final` passed all 3 HTTP tests in 121 s on clean head `87a458ec611c`. The reset cases do not force a `Share` error and are not evidence for the classification.
- `5119597971`: fixed in `3f869d3f`. `shutdown` stores `STOP` while holding `HANDOFFS` before `notify_all`; the existing Ctrl-C cleanup case passed in the same suite.
- `5119597975`: fixed in `3f869d3f`. `TcpState::retire_or_take` marks only connections with pending read/write state and purges idle connections; `cargo test -p tcp-protocol` passed 47 tests, including the new retirement regression test.
- `5119597980`: merge `117bb924` retains both `poolhttp` and `faultprb` and updates the pinned app count to 58. `review-merge-check` passed `cargo xtask check` in 95 s on the resolved tree. `review-final-verify` passed `cargo xtask verify` on clean head `50b6d1993ffce11ca96b69935d77ab46af83b685` in 996 s; its scope was the gate, x86_64 and x86_64-mmu, with x86_32, riscv64, riscv32, psx and boot-test left to CI. CI run `53223955275` on `87a458ec` initially had a riscv64 `ipc_bugs` prompt-timeout failure; the authorized retry job `164828094393` passed, and the run finished with conclusion `success` and all check runs successful. `review-ipc-bugs-riscv64` also passed all 12 tests locally in 6 s on the same head.
- `5119597982`: the maintainer accepted the current pending-request behavior. The plan, architecture contract, implementation log and PR description now state that the old channel completes pending requests with `Closed(Local)` on `Adopt`; no `Busy` behavior was added.

## Review 6587299063

- `5120001230`: fixed by `cd44d971`. `poolhttp::share_should_continue` now owns the failed-`Share` classification, and `share_errors_continue_except_for_transport` pins every `TcpClientError` variant: only `Transport` stops the accept loop. The pre-commit `review-share-predicate-tests-final` passed all 3 tests and `review-share-predicate-check-r2` passed the gate in 46 s; the first gate run failed because an import cleanup removed `TcpClientError` still used by the HTTP response signatures, and restoring it fixed the cause. `review-tcp-http-final` remains general HTTP regression coverage only: its reset cases do not force a `Share` error and are not evidence for this classification.
- Clean code head `cd44d97141f9c636135ffff42a6ba5fe7fd7f29b`: `review-share-predicate-clean-check` **PASS exit=0, 42 s** (`cargo xtask check`); `review-share-predicate-clean-tests` **PASS exit=0, 1 s** (all 3 `poolhttp` tests). The docs-only commit recording these verdicts follows the verified code head.

## Review 6587532730

- `5120192210`: restored the `5119597967` disposition in `Review 6586838084`; the reset-case correction remains explicit there and in the `5120001230` record.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | resume.sh refused the pre-existing dirty worktree; preserved it in a stash before fast-forwarding the PR branch | ENV-TRAP | one stash and one branch update
M0 | the first cargo xtask check ran out of disk space while writing generated user-space artifacts | ENV-TRAP | removed target/rosx-user and reran the gate
M1 | the first wire-only cargo xtask check found the new Request variants missing from tcpd's exhaustive dispatch | TASK | one defensive-dispatch compile-fix round
M1 | the first daemon-route gate rejected the wire-only defensive fallback as unreachable after both variants were routed | TASK | removed the fallback and reran the gate
M2 | the first client refactor compile runs found an unused import and a Vec removal type mismatch | TASK | one targeted compile-fix round
M2 | later client compile runs found a test-only Drain constructor and a matcher delimiter error | TASK | two targeted compile-fix rounds
M3 | the first tcp_http host compile found an unused `report` local in the new ps assertion | TASK | one targeted compile-fix round
M3 | workspace-wide rustfmt check reported extensive pre-existing formatting differences | ENV-TRAP | no files reformatted; targeted compilation and the gate used instead
M4 | the first m4-httpd-r1 attempt never ran because another worktree's xtask verify held the host | ENV-TRAP | one quiet-host wait and rerun
M4 | the initial results parser and renderer needed content-regex, missing-summary and Markdown-column corrections | TASK | three targeted validation rounds
V | the first full verify timed out in fat_partition_flow after a kernel rebuild; the isolated x86_64 rerun passed | ENV-TRAP | one targeted rerun and a fresh full verification
V | tcp_slirp typed the final probe before the shell prompt after ip ping; the test now waits for a fresh prompt | TASK | one test-only synchronization commit
V | another worktree held the host while a full verify was queued; the queued process was cancelled before execution | ENV-TRAP | one quiet-host wait before the real run
V | M2's connect matcher ignored tcpd's Closed(Refused) reply, leaving the first probe running and causing the harness retry/sendkey panic | TASK | one matcher fix, one regression test and a targeted QEMU rerun
V | four full verifies stopped in different first-boot targets while other worktrees ran checks; each isolated target passed | ENV-TRAP | four full attempts and four targeted reruns
