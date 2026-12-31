# TCP event-loop server — implementation evidence log

Parent document: `plans/tcp-event-loop-server.md`. Base: `main@d37bf19`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.
- M0 design review: the change is confined to host tests in `apps/tcpd/src/{server,core}.rs`; L4 ownership stays in `tcpd`, every clock input remains explicit `now_ms`, and no wire, `system`, kernel, dependency, `unsafe`, or 486-floor change is made. `Server` keeps its 2 KiB stack pin and the existing connection release paths are untouched.
- M0 design review: the existing `a_pending_request_blocks_the_same_kind_on_another_connection` pin covers a second `Recv` answering `Busy`, and the `bad`/`busy` helpers plus `a_foreign_connection_answers_bad_connection` pin `Err.conn == 0`; `a_resent_accept_is_swallowed_and_the_next_connection_waits_for_a_real_one` covers the swallowed `Accept`. The new tests cover simultaneous pending `send`/`recv` and detached `FinWait2` attendance. No architecture-document claim becomes false, so no doc edit belongs in M0.
- M0 design review (checklist sections 1–2): no module, dependency, production signature or release route changes. The tests use the existing `Server`/`Core` and `ConnId` types; the close pin exercises the existing `complete` path, and the `FinWait2` pin leaves `abort_slot` and generation-based release routing untouched.
- M0 review questions: (1) document claims still match the code because M0 only pins current behaviour; (2) no lower-layer type or trait is named by a new production API; (3) no release path is added or rerouted; (4) no production create/release loop or cost is added; (5) nothing is added to `system` or `protocol/*`; (6) no existing number changes, and the 300 s, 32-connection and 2 KiB pins remain; (7) x86_32 has no production footprint or instruction change, and its three TCP integration cases pass.

## Milestones

### M0 — pin the behaviour

Edits, all in host test modules; no production code changes:

- New `close_with_send_and_recv_pending_answers_one_closed` in `apps/tcpd/src/server.rs`: both requests are pending on one connection, and `close` returns one `Ack` plus one `Closed`, not one reply per request. The existing second-`Recv`/`Busy`, zero-`conn` error, and swallowed-`Accept` pins remain in `a_pending_request_blocks_the_same_kind_on_another_connection`, `a_foreign_connection_answers_bad_connection`, and `a_resent_accept_is_swallowed_and_the_next_connection_waits_for_a_real_one`.
- New `a_detached_fin_wait_two_survives_the_idle_reap_while_attended` in `apps/tcpd/src/core.rs`: after the peer ACKs our FIN, the detached slot is in `FinWait2`; it survives the 300 s idle deadline while attended, then is reaped at the next 300 s deadline after attendance ends.

Build setup for the integration runs: `cargo xtask build x86_64` and `cargo xtask build x86_32` completed and staged the kernels, chain binaries and unified boot disks.

Gate, on head `3132d9e525e6` with these edits uncommitted (so the suite verdicts carry `DIRTY-TREE`):

- `cargo test -p tcpd`: 100 passed, 0 failed. This proves the new pins pass against the unchanged state machine.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check-final cargo xtask check`: PASS, exit=0, head `3132d9e525e6`, 39 s. This proves style, architecture, mode, ISA and workspace unit-test checks still pass on the final edited tree.
- `env ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/hidden-pixel/target/rosx/release/rosx bash .claude/skills/xtask-verify/scripts/suite.sh m0-tcp-x86_64 cargo test -p tests-integration --test tcp_slirp --test tcp_listen --test tcp_http -- --test-threads=1`: PASS, exit=0, head `3132d9e525e6`, 162 s; `tcp_http`, `tcp_listen` and `tcp_slirp` each ran one test and passed.
- The same command with `ROSX_ARCH=x86_32` and `ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/hidden-pixel/target/rosx-i486/release/rosx-x86_32` (suite `m0-tcp-x86_32`): PASS, exit=0, head `3132d9e525e6`, 160 s; all three cases ran and passed.

What it proves: every M0 behaviour is pinned by a host test, and the existing guest TCP behaviour is unchanged on both required x86 architectures. No integration case was skipped.

M0 commit: `4aff559e29498ff48fe0368e209e231202596ba8` (pushed to `plan-tcp-event-loop-server`).

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | by-hand-env found missing x86_64 kernel and x86 chain artifacts; built both x86 images before integration | ENV-TRAP | 2 builds
M0 | cargo fmt --all -- --check reported pre-existing workspace formatting differences and is not a repo gate | ENV-TRAP | 0 rounds; no files changed
