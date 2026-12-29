# TCP server groundwork — implementation evidence log

Parent document: `plans/tcp-server-groundwork.md`. Base: `main@c8d18a0`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.

## Milestones

### M0 — pin the behaviour

Edits, all in `apps/tcpd/src/core.rs`, host tests only, no production change:

- New `a_passive_close_keeps_its_slot_for_thirty_seconds`: peer FIN (`Established` to `CloseWait`), owner `close` (FIN out, `CloseWait` to `Closing`), peer ACK of our FIN (`Closing` to `LastAck`): the slot stays owned (`owner_of == Some(1)`), the only deadline is the ACK plus 30 s (`next_deadline() == Some(30_300)` with the ACK at 300), and the slot frees only at the deadline. This is the behaviour M4 flips.
- New `a_syn_on_a_time_wait_four_tuple_draws_nothing`: a bare SYN whose four-tuple matches a `TimeWait` slot, sequence past its `rcv_nxt`, draws no output and no notice and leaves the slot untouched — the plan's "today it is ignored"; M5 gives it the RFC 1122 reuse.
- Strengthened `time_wait_expires_at_thirty_seconds` with `owner_of` assertions around the expiry, so active-close slot retention is explicit and not carried by the deadline alone.
- Already pinned before this milestone, no edit needed: `the_ninth_connect_answers_too_many_connections` (the ninth `connect` fails) and `a_syn_with_no_free_slot_is_ignored` (a SYN with a full table draws nothing).

Gate, every run on head `ebf00f88ce63` with the edits above uncommitted (the gate runs before the commit; the verdicts carry `DIRTY-TREE`):

- `cargo test -p tcpd`: 93 passed, 0 failed. Proves the two new and the strengthened test pass against the unchanged state machine.
- `cargo xtask check` (suite `check`): PASS, exit=0, 227 s. Proves the style, arch, modes and ISA rules and the workspace unit tests still hold.
- `tcp_slirp` and `tcp_listen` on x86_64 (suite `tcp_m0_x86_64`, kernel `target/rosx/release/rosx`): PASS, exit=0, 97 s; both targets ran, one test each, one passed each.
- `tcp_slirp` and `tcp_listen` on x86_32 (suite `tcp_m0_x86_32`, kernel `target/rosx-i486/release/rosx-x86_32`): PASS, exit=0, 94 s; both targets ran, one test each, one passed each.

What it proves: every M0 claim — the passive close keeps its slot 30 s, the active close keeps it 30 s, the ninth `connect` fails, a full-table SYN draws nothing, a `TimeWait` four-tuple SYN draws nothing — is pinned by a host test, and the existing guest behaviour is unchanged on both arches. The "at most 8 new connections per 30 s" figure stays arithmetic from the constants until M3 measures it under load, as the plan assigns. The plan's remaining `Unverified` claims belong to M2, M3 and M6 and are untouched here.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
