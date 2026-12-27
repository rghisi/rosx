# TCP listen and accept — implementation evidence log

Parent document: `plans/tcp-listen-and-accept.md`. Base: `main@b6f42f3`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.
- M0: the plan's one **Unverified:** claim (which bit of `ConnId` is free for a listener id) is explicitly assigned to M2 by the plan, which settles it from `ConnId::from_parts` and pins it with a test; M0's work does not touch it, so M0 settles nothing and changes no claim.
- M0 design review: `docs-for.sh` lists only `docs/architecture/network-and-ip.md`; none of its invariants change — the change is two host tests, and `apps/tcpd/src/core.rs`'s tests must keep the three pinned answers true (bare SYN to an unknown four-tuple → `RST|ACK` sequence 0; SYN-ACK to an unknown four-tuple → `RST` echoing its acknowledgement; repeated SYN-ACK to an established connection → ignored). No stop-and-ask path fires.

## Milestones

### M0 — pin the behaviour

Edits: `apps/tcpd/src/core.rs` gains two host tests. `a_syn_ack_for_an_unknown_four_tuple_draws_a_rst` pins today's answer to a SYN-ACK for an unknown four-tuple: a bare `RST` whose sequence is the segment's acknowledgement field and whose acknowledgement is the segment's sequence plus one (the SYN byte). `a_repeated_syn_ack_after_the_handshake_is_ignored` pins a SYN-ACK that arrives again after the connection is `Established`: no notice, no output, the connection stays usable. The bare-SYN answer was already pinned by `an_unknown_segment_without_ack_draws_a_rst_with_zero_sequence` (`RST|ACK`, sequence 0); no new test duplicates it.

Gate, on head `406bbef0` with the M0 edits in the tree:

- `cargo test -p tcpd`: 52 passed, 0 failed.
- `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check`: `PASS m0-check exit=0 head=406bbef0527d seconds=266 DIRTY-TREE`. The dirty tree is the M0 edits themselves, committed next; the content the gate saw is the commit's content.
- `tcp_slirp` on x86_64 (`ROSX_ARCH=x86_64`, kernel `target/rosx/release/rosx`, suite `tcp-slirp-x86_64`): `PASS exit=0 head=406bbef0527d seconds=44`; the log shows `tcp_crosses_slirp_to_the_host ... ok` in 41.93 s — the test ran, it was not skipped.
- `tcp_slirp` on x86_32 (`ROSX_ARCH=x86_32`, kernel `target/rosx-i486/release/rosx-x86_32`, suite `tcp-slirp-x86_32`): `PASS exit=0 head=406bbef0527d seconds=42`; the log shows the test ok in 41.72 s.

What it proves: the three answers the listen feature reroutes are now pinned on the host — a bare SYN to an unknown four-tuple draws `RST|ACK` with sequence 0, a SYN-ACK to an unknown four-tuple draws `RST` echoing its acknowledgement, and a repeated SYN-ACK to an established connection is ignored. M1 changes only the listened-port case and must keep these three for every other four-tuple.

Commit: `bd3bc9d3` (pushed). The pre-commit hook ran the full `cargo xtask check` on it: all stages green.

Not run at M0: the full integration suites and `cargo xtask verify` — only the `tcp_slirp` target on x86_64 and x86_32, as the gate names.

Retro (step end): signals show no reverts, no fix-shaped commits and no first-run gate failures.

Friction: none.

Lesson: none.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
