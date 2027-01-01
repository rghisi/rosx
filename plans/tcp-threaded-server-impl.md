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

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | resume.sh refused the pre-existing dirty worktree; preserved it in a stash before fast-forwarding the PR branch | ENV-TRAP | one stash and one branch update
M0 | the first cargo xtask check ran out of disk space while writing generated user-space artifacts | ENV-TRAP | removed target/rosx-user and reran the gate
M1 | the first wire-only cargo xtask check found the new Request variants missing from tcpd's exhaustive dispatch | TASK | one defensive-dispatch compile-fix round
M1 | the first daemon-route gate rejected the wire-only defensive fallback as unreachable after both variants were routed | TASK | removed the fallback and reran the gate
