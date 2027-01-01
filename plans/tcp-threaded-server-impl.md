# TCP threaded server — implementation evidence log

Parent document: `plans/tcp-threaded-server.md`. Base: `main@3219e64`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M0 found both prerequisites already landed on `origin/main@0100214c`: the event-loop server and `usrlib::sync` are present. Static `Mutex::new` and `Condvar::new` are already used by `apps/syncprb` (and the allocator uses a static mutex), so no prerequisite or constructor change was needed.
- M0 reused the existing host pins for foreign-owner requests, the swallowed `Accept`, and the held-connection lease. No production code changed in this milestone.
- M1 wire: the maintainer approval recorded in the plan and PR covers `Share`/`Adopt` and the `protocol/tcp` wire change. The new tags are `0x08`, `0x09` and `0x18`; frames remain 60 bytes, no error code or `system`/kernel interface changes, and no new `unsafe`. `protocol/tcp` continues to hold numbers and layouts only. Until the client milestone, existing client and event APIs classify `Shared` as an unexpected protocol reply.

## Milestones

### M0 — pin the behaviour

No source edits were needed. The existing `tcpd` tests already pin the three behaviours, and the prerequisite apps provide compile-time static-constructor coverage.

- `cargo test -p tcpd -- --test-threads=1` → 104 passed, 0 failed. This includes `a_foreign_connection_answers_bad_connection`, `a_resent_accept_is_swallowed_and_the_next_connection_waits_for_a_real_one`, and `a_held_connection_keeps_the_lease_alive`.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check-retry cargo xtask check` → `PASS`, exit 0, head `761497c23342`, 105 seconds. The first `m0-check` attempt failed with `No space left on device`; after removing only generated `target/rosx-user`, the retry passed. The gate compiled `apps/syncprb`, whose statics use both `Mutex::new` and `Condvar::new`.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-build-x86_64 cargo xtask build x86_64` → `PASS`, exit 0, 52 seconds; the x86_32 build (`m0-build-x86_32`) also passed, exit 0, 3 seconds. These supplied the real kernels and boot artifacts for the integration runs.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-tcp-x86_64 env ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/glowing-comet/target/rosx/release/rosx cargo test -p tests-integration --test tcp_slirp --test tcp_listen --test tcp_http -- --test-threads=1` → `PASS`, exit 0, 234 seconds; four tests passed (`tcp_http` two, `tcp_listen` one, `tcp_slirp` one).
- The same command with `ROSX_ARCH=x86_32` and `ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/glowing-comet/target/rosx-i486/release/rosx-x86_32` (suite `m0-tcp-x86_32`) → `PASS`, exit 0, 231 seconds; the same four tests passed.

What it proves: the unchanged base already has both prerequisites, static synchronization constructors compile in the real app, and the required TCP behaviour is pinned on both x86 architectures.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | resume.sh refused the pre-existing dirty worktree; preserved it in a stash before fast-forwarding the PR branch | ENV-TRAP | one stash and one branch update
M0 | the first cargo xtask check ran out of disk space while writing generated user-space artifacts | ENV-TRAP | removed target/rosx-user and reran the gate
M1 | the first wire-only cargo xtask check found the new Request variants missing from tcpd's exhaustive dispatch | TASK | one defensive-dispatch compile-fix round
