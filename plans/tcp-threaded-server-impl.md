# TCP threaded server — implementation evidence log

Parent document: `plans/tcp-threaded-server.md`. Base: `main@3219e64`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0 found both prerequisites already landed on `origin/main@0100214c`: the event-loop server and `usrlib::sync` are present. Static `Mutex::new` and `Condvar::new` are already used by `apps/syncprb` (and the allocator uses a static mutex), so no prerequisite or constructor change was needed.
- M0 reused the existing host pins for foreign-owner requests, the swallowed `Accept`, and the held-connection lease. No production code changed in this milestone.
- M1 wire: the maintainer approval recorded in the plan and PR covers `Share`/`Adopt` and the `protocol/tcp` wire change. The new tags are `0x08`, `0x09` and `0x18`; frames remain 60 bytes, no error code or `system`/kernel interface changes, and no new `unsafe`. `protocol/tcp` continues to hold numbers and layouts only. Until the client milestone, existing client and event APIs classify `Shared` as an unexpected protocol reply.
- M1 daemon: `Core` owns connection identity, ticket validation and the ownership change; `Server` owns per-channel pending requests. `Adopt` does not rewrite `listener_origin`, so the existing lease rule remains in `Core::listener_held`. The temporary wire-only dispatch fallback was removed when the real routes landed; the final match is exhaustive.
- M1 open choice: `Share` leaves a pending send/receive intact. A successful `Adopt` completes those old requests with `Closed(Local)` before the new owner's `Ack`. This preserves one request/one reply and prevents two channels from consuming the same connection; the behaviour is pinned by `share_allows_a_pending_request_and_adopt_answers_it_on_the_old_channel`.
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

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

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
