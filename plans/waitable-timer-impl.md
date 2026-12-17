# Waitable timer — implementation evidence log

Parent document: `plans/waitable-timer.md`. Base: `main@5b94486`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M4's proof test uses `ip ping <unanswered on-link address> 2`, not `1` (maintainer approved 2026-12-17). Reason: M0 measured that the `ip` client's `PING_TIMEOUT_MS = 2000` expires before the ARP give-up at about 3000 ms, so a count-1 ping can never print `Destination Host Unreachable`, fixed daemon or not. The plan text carries the same change.
- M4's medium is the `spawn_ne2k_isa` multicast netdev (the `ip_inject` medium), not slirp. Reason: the multicast medium has no ARP responder by construction, so "unanswered on-link address" is deterministic; slirp's answer policy for unused addresses is out of our control.
- The M0 granularity probe and the baseline scenario ran from an uncommitted probe crate (`/tmp/opencode/tprobe`) and an uncommitted harness file (`tests-integration/tests/m0_probe_tmp.rs`), per the plan's "not committed" instruction. The harness file stays in the working tree (untracked) for reuse and re-run at M4, and is deleted before the V commit.

## Milestones

### M0 — pin the behaviour

Edits (tests only, no production code):

- `kernel/src/future/mod.rs`: `completing_an_attached_time_future_reports_to_the_waitset_and_wakes_its_waiter` — registers a `TimeFuture`, attaches it to a waitset under tag 4, blocks a task as a waitset waiter, completes the timer through `FutureRegistry::complete` (the timer path), asserts the task wakes and the waitset reports the child with its tag. Settles Unverified item 2: the waitset path for a time future works end to end in the registry.
- `kernel/src/scheduler/timer.rs`: `add_sleep_with_zero_millis_is_due_at_the_same_now` — `add_sleep(1000, 0, h)` is not due at 999 and is returned by `pop_expired(1000)`. Settles the zero-delay claim behind `TimerStart(0)`.

Gate: `cargo test -p kernel -- --test-threads=1` — 710 passed, 0 failed (the two new tests pass individually and in the suite). `cargo xtask check` through `suite.sh --no-quiet check`: `PASS check exit=0 head=d9722aa19777 seconds=29 DIRTY-TREE` — the DIRTY-TREE flag is the uncommitted milestone itself; all check stages green in `target/suite-logs/check.log`.

Unverified item 1 — expiry granularity, measured with the uncommitted `tprobe` app (a `Now()`/`Syscall::sleep`/`Now()` loop, 10 samples per delay), run in QEMU on the release kernels built from this tree (kernel production code unchanged from `main@5b94486`):

| sleep request | x86_64 delta (10 samples) | x86_32 delta (10 samples) |
|---|---|---|
| 1 ms  | 10 ms (sample 0: 30 ms) | 10 ms (sample 0: 50 ms) |
| 10 ms | 10 ms | 10 ms |
| 15 ms | 20 ms | 20 ms |

The granularity is a multiple of the 10 ms tick, rounded up — the plan's expectation holds on both arches. The first sleep after boot inflates (30 ms on x86_64, 50 ms on x86_32 in these runs); steady state matches the tick exactly. No sample showed an overshoot beyond the tick rounding or the first-sample inflation.

Unverified items 3 and 4 — baseline and medium. Ran today's `ipd` (unmodified) on the mcast medium (`spawn_ne2k_isa("230.0.0.2:19435")`): `ip config 10.9.9.1/24`, then `ip ping 10.9.9.99 1`, then a 10 s quiet watch:

- x86_64: the command printed `icmp_seq=1 no reply` and `ping: 1 transmitted, 0 received, 100% loss` at 2.51 s; the 10 s watch saw only the prompt — no `Destination Host Unreachable`, no further output.
- x86_32: identical, 2.46 s to the same output, 10 s quiet.

So on today's `ipd` the ARP retry and give-up never run without other traffic (the ~2.5 s is the client's own 2 s timeout plus round-trip). Medium decision: mcast, for the reason under Decisions taken.

New finding (recorded for M4): the give-up lands at about 3000 ms (`arp_cache.rs`: the flight starts at t=0 with attempt 1, retries at 1 s and 2 s, exhausts at 3 s) but the `ip` client waits only 2000 ms per sequence, so the M4 proof test uses count 2 (see Decisions taken). M4's elapsed bounds stay 2.5 s–8 s: the second sequence's wait window covers the give-up at about 3 s.

Commit SHA: recorded in the next commit (per the step rule).

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
