# Waitable timer — implementation evidence log

Parent document: `plans/waitable-timer.md`. Base: `main@5b94486`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- M4's proof test uses `ip ping <unanswered on-link address> 2`, not `1` (maintainer approved 2026-12-17). Reason: M0 measured that the `ip` client's `PING_TIMEOUT_MS = 2000` expires before the ARP give-up at about 3000 ms, so a count-1 ping can never print `Destination Host Unreachable`, fixed daemon or not. The plan text carries the same change.
- M4's medium is the `spawn_ne2k_isa` multicast netdev (the `ip_inject` medium), not slirp. Reason: the multicast medium has no ARP responder by construction, so "unanswered on-link address" is deterministic; slirp's answer policy for unused addresses is out of our control.
- The M0 granularity probe and the baseline scenario ran from an uncommitted probe crate (`/tmp/opencode/tprobe`) and an uncommitted harness file (`tests-integration/tests/m0_probe_tmp.rs`), per the plan's "not committed" instruction. The harness file stays in the working tree (untracked) for reuse and re-run at M4, and is deleted before the V commit.
- M1: `TimerStart`'s deadline add saturates (`TimerManager::add_sleep`); the user controls only `millis`, and `now` is the kernel clock, so saturation covers the whole wrap surface. `pop_expired` computes `now + 1` and would overflow at `now = u64::MAX`, a value the system clock (ms since boot) cannot reach; left as is, no todo — the saturation removes the only reachable wrap path.
- M1: `Syscall::sleep`'s registry-full fallback is `task_yield()` (the plan's choice), replacing today's ignored `FutureCapacityExhausted` return; both degrade to "return without having slept".
- M2: `git add -A` once staged the untracked M0 probe into the M2 commit; amended it out before pushing, the probe stays untracked as decided.
- M3: `ArpCache::next_deadline` uses `saturating_add` for `last_ms + RESOLVE_RETRY_MS`, matching the kernel's saturating deadline add (M1). No behavioural difference at any reachable timestamp; the invariant "u64 arithmetic only, no wrap" holds by construction.
- M3 invariants kept: every clock reading enters the stack core as a `now_ms` parameter — `next_deadline` takes none because it reads stored timestamps only (the plan's stated exception). No test-only production surface — `next_deadline` has the `ipd` daemon loop (M4) as its production caller. Cost: `ArpCache::next_deadline` is O(flights), bounded by `MAX_CONCURRENT_RESOLVES = 8`.
- M4: a timer whose `waitset_attach` fails is dropped from the armed set instead of retried; the deadline re-evaluates on the next wake and arms a fresh timer, and the orphaned future is swept with the task. The path is unreachable in practice (the waitset holds 2 + at most 8 of its 16 children).
- M4: the daemon's `waitset_wait` match lost its old `Ok((child, _))` catch-all for the service request; the request arm now names `SERVICE_REQUEST_TAG` and a final `Ok(_) => {}` covers tags the daemon never attaches. The unconditional `daemon.tick()` after every wake stays, so the timer arm needs no tick of its own.
- M4: the re-arm point is after the unconditional tick, once per wake — a timer fired in this iteration is already dropped from the armed set when the re-evaluation runs.
- M1 invariants kept, with the code that must keep them true: `handle_syscall` only routes — the number moved between domain lists in `kernel/src/syscall/mod.rs` and nothing else changed there. `decode` is pure — `futures::decode` accepts any `millis` and rejects nothing. The `hosts.rs` structs own the `kernel()` calls — `KernelFuturesHost::timer_start` is the only new caller of `Kernel::timer_start`. The timer future keeps its owner and group stamp — `Kernel::timer_start` registers under the passed owner exactly as `Kernel::sleep` did, so the death sweep and group reclaim need no change. The kernel stays the single authority — the deadline is computed kernel-side from `get_system_time()`. No test-only production surface — `Syscall::timer_start` has `sleep` and (at M4) `ipd` as callers.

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

Commit SHA: `a955d74` (written in the M1 commit, per the step rule).

### M1 — `TimerStart` on number 1, `Sleep` leaves the kernel

Edits:

- `system/src/syscall_numbers.rs`: `Sleep` renamed to `TimerStart`, number stays 1, in the enum, `TryFrom` and the round-trip test. This is the plan's approved `system` ABI change.
- `kernel/src/kernel.rs`: `Kernel::sleep` becomes `Kernel::timer_start(millis, owner) -> Option<FutureHandle>` — register, `add_sleep`, return the handle, no wait. The exhaustion test moved to `timer_start_reports_exhaustion_instead_of_panicking` asserting `None`.
- `kernel/src/syscall/futures.rs`: `Request::TimerStart { millis }`, `FuturesHost::timer_start`, the decode arm (any `millis` is a valid request), the handle arm (`pack()` or `FutureCapacityExhausted`), the fake host's `timers` script and two tests: `decode_carries_any_millis_without_rejection` (0, 50, `u64::MAX`) and `timer_start_packs_the_handle_or_reports_capacity`.
- `kernel/src/syscall/process.rs` + `hosts.rs`: the `Sleep` request, the `ProcessHost::sleep` method, its fake field/method and its test assertions deleted; `KernelFuturesHost::timer_start` forwards to `Kernel::timer_start(millis, current_group_owner())`.
- `kernel/src/syscall/mod.rs`: number 1 moved to `Domain::Futures` in `domain()` and in the dispatch test.
- `kernel/src/scheduler/timer.rs`: the deadline add saturates; `add_sleep_saturates_the_deadline_instead_of_wrapping` pins it (an un-saturated wrap would expire at 4 and be returned by `pop_expired(50)`'s neighbour window; the test asserts the near-MAX timer is not due while an ordinary one is, and stays un-due late).
- `usrlib/src/syscall.rs`: `Syscall::timer_start(ms) -> Option<UserFutureHandle>`; `Syscall::sleep(ms)` keeps its signature and is `timer_start` plus `wait_future`, with `task_yield()` when the registry is full. The 51 call sites are unchanged.
- Docs: `syscall-edge.md` (TimerStart in the futures domain; `Sleep` is no longer a kernel syscall) and `ipc-and-futures.md` (the waitable time future, its consumption routes, exhaustion and the per-call cost).

Gate: `cargo test -p kernel -p system -p usrlib -- --test-threads=1` — kernel 713 passed, system 170 passed, usrlib 3 passed. `cargo xtask check` through `suite.sh --no-quiet check`: `PASS check exit=0 head=a955d7421676 seconds=31 DIRTY-TREE` (the dirty tree is the uncommitted milestone). Boot-to-prompt on both arches after `cargo xtask build x86_64` and `x86_32`: `boot_shell_and_exit_status_share_one_session ... ok` under `ROSX_ARCH=x86_64` (7.22 s) and under `ROSX_ARCH=x86_32` (7.20 s) — every app and daemon in the boot set now sleeps through `timer_start` + `wait_future`. No `unsafe` count change (`xtask/style-baseline.txt` untouched; check-style green).

Review questions (checklist): 1. the two doc claims changed with the code are in the same commit; 2. no lower-layer type named beyond the existing traits; 3. the wrong-route release is the death sweep, unchanged — the future keeps its owner stamp; 4. create-one costs one register + one BTreeMap entry (stated in the doc); 5. the `system` change is the plan's pre-approved rename, no new field; 6. the plan's "Today" section is now stale by design and M5 rewrites the doc claims; 7. x86_32 cost: no new atomics, `u64` saturating add only, no footprint change worth stating.

Not run: the QEMU suites beyond the named boot cases — unit tests are not the suites.

Commit SHA: `bedacdf` (written in the M2 commit, per the step rule).

### M2 — a waitset waits on a timer end to end

Edits:

- `apps/waitset/src/main.rs`: a timer round — two timers (`timer_start(30)` and `timer_start(60)`) and one IPC accept future attached to the app's one waitset under tags 77/88/99. The IPC message is sent after the attaches, so the completion order is ipc (77), short (88), long (99). The app prints each observed event tag (`waitset timer: event <tag>`) and the round verdict (`waitset timer: order ok|fail`); each child is consumed — the IPC child through `wait_for_message`, the timer children through `WaitFuture` checked for 0. The final `waitset complete` line now also folds in the timer verdict.
- `tests-integration/tests/waitset_timer_order.rs`: runs the demo from the shell and asserts the three event lines appear in completion order, the order verdict is ok, the final line is ok and no `fail` appears anywhere in the window.

Gate: `cargo xtask check` through `suite.sh --no-quiet check`: `PASS check exit=0 head=bedacdf8b9df seconds=16 DIRTY-TREE` (the dirty tree is the uncommitted milestone). `waitset_timer_order` on both arches: `a_waitset_wakes_on_two_timers_and_an_ipc_future_in_completion_order ... ok` under `ROSX_ARCH=x86_64` (1.97 s) and under `ROSX_ARCH=x86_32` (1.83 s). Regression: `shell_single_shots_share_one_session ... ok` (3.71 s, x86_64) — the demo's existing round, negative and drop assertions are unchanged by the new timer lines.

Not run: the full QEMU suites — unit tests and the named cases are not the suites.

Commit SHA: `fa2c5fb` (written in the M3 commit, per the step rule).

### M3 — stack core: `next_deadline`

Edits:

- `apps/ipd/src/arp_cache.rs`: `ArpCache::next_deadline(&self) -> Option<u64>` — the earliest `last_ms + RESOLVE_RETRY_MS` over live flights, `None` without flights; pure, no `now`, no mutation. Five host tests: none without flights; one flight gives `last_ms + RESOLVE_RETRY_MS`; two flights give the earlier; the value moves after `deadlines()` records a retry; the flight disappears after `learn` and after exhaustion.
- `apps/ipd/src/stack.rs`: `Stack::next_deadline` forwards to the cache — the single place a later timed state would merge. One transcript test over `MockDevice`: `send_ip` to an unresolved neighbour arms the deadline at 1000, `tick` at each deadline emits the retry frame (sent count 2 then 3) and moves the deadline, the third deadline gives `Event::Unreachable`, and the deadline is then `None`.

Gate: `cargo test -p ipd` — 40 passed, 0 failed. `cargo xtask check` through `suite.sh --no-quiet check`: `PASS check exit=0 head=fa2c5fb3c4d8 seconds=17 DIRTY-TREE` (the dirty tree is the uncommitted milestone).

Not run: the QEMU suites — unit tests are not the suites.

Commit SHA: `4278929` (written in the M4 commit, per the step rule).

### M4 — `ipd` loop on the timer, the proof test

Edits:

- `tests-integration/tests/ip_arp_retry.rs`: the proof test — mcast medium, `start_ipd`, `ip config 10.9.9.1/24`, `ip ping 10.9.9.99 2`, assert `Destination Host Unreachable` and elapsed 2.5 s–8 s (count 2 per the M0 finding).
- `apps/ipd/src/main.rs`: the loop keeps the accept and NE2K futures across iterations and adds an armed-timer set `Vec<(UserFutureHandle, u64 deadline)>` with `TIMER_TAG = 3`. After each wake: every armed timer is attached to the fresh waitset; a timer child is consumed with `wait_future` and dropped from the set; after the unconditional `daemon.tick()`, `stack.next_deadline()` arms one timer for `deadline - now` (saturating) when no armed deadline is `<=` it. The request arm now names `SERVICE_REQUEST_TAG` explicitly.

Red run (against the M3 head, before the refactor): `an_unanswered_on_link_ping_reports_unreachable_without_other_traffic` FAILED — `the give-up never reached the ping client with no other traffic; elapsed 4.987211713s`, output `icmp_seq=1 no reply / icmp_seq=2 no reply / ping: 2 transmitted, 0 received, 100% loss`. This is the M0 baseline: no wake, no retry, no give-up.

Green run and regression:

- `ip_arp_retry` green on x86_64 (`ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=<abs> cargo test -p tests-integration --test ip_arp_retry -- --test-threads=1`): 1 passed; the give-up reached the ping client, elapsed inside 2.5 s–8 s.
- `ip_arp_retry` green on x86_32 (same command, `ROSX_ARCH=x86_32`, kernel `target/rosx-i486/release/rosx-x86_32`): 1 passed, elapsed 5.80 s.
- Regression `ip_inject` (x86_64): 1 passed. Regression `ip_slirp` (x86_64): 1 passed.
- Gate: `PASS check exit=0 head=4278929746b7 seconds=15 DIRTY-TREE` (dirty = the M4 files awaiting this commit; log `target/suite-logs/check.log`).

Commit SHA: `d7debdb` (written in the M5 commit, per the step rule).

### M5 — documentation

Edits:

- `docs/architecture/network-and-ip.md`: the IP-architecture paragraph gains the loop sentence — both accept futures retained across iterations, one kernel timer armed per wake against `Stack::next_deadline` (earliest live-flight retry deadline), so the bounded 1 s × 3 resolve and its give-up advance with no other traffic — and the Proofs sentence gains `ip_arp_retry` (unanswered on-link ping on the mcast medium reports `Destination Host Unreachable`).
- `docs/architecture/syscall-edge.md`: the `TimerStart` sentence split out of the dispatch paragraph into its own paragraph (decode accepts any relative `millis` and rejects nothing; the host registers under task and group owner, arms from the monotonic clock, answers the packed handle; `usrlib` `Syscall::sleep` composes `timer_start` + `WaitFuture`; deadline-paced daemons like `ipd` call `Syscall::timer_start` directly and consume the fired future under their own waitset tag), plus one new invariant bullet: time futures carry relative delays, the kernel computes the deadline, registers never carry an absolute one (the open decision record linked).
- `docs/architecture/ipc-and-futures.md`: the time-future paragraph gains the pacing sentence — waitset attachment is what makes the timer a pacing tool; `ipd` re-evaluates `Stack::next_deadline` after every wake, arms one timer per deadline, consumes the fired child under its own tag (pointer to `network-and-ip.md`, proof `ip_arp_retry`).
- `docs/decisions/timer-absolute-deadline-variant.md`: left open (only the maintainer closes decision records).

Stale-claim gate: `grep -rn "Syscall::sleep(" docs` — two hits, both non-stale: `docs/todo/daemons-pace-with-sleep-instead-of-a-timer-waitset.md` (names the other daemons; already calls `ipd` the reference) and `docs/decisions/timer-absolute-deadline-variant.md` (describes `Syscall::sleep` as start + wait in usrlib, not a kernel syscall).

Gate: `PASS check exit=0 head=d7debdbe996a seconds=15 DIRTY-TREE` (dirty = the M5 docs and this log awaiting the commit; log `target/suite-logs/check.log`). Stale-claim grep clean as above.

Commit SHA: `a848e68` (written in the V commit, per the step rule).

## V — merge evidence

`cargo xtask verify` on the M5 head, through `xtask-verify` (`ROSX_KERNEL_ELF`/`ROSX_ARCH` unset so verify builds its own kernels):

- Verdict: `PASS verify exit=0 head=a848e6893acc seconds=401 DIRTY-TREE` (dirty = the untracked M0 probe file only; log `target/suite-logs/verify.log`).
- Log end stamps confirm the suite ran to completion: `==> boot-test: 26 checkpoints, 0 failures, 0 skipped`, `==> verify: gate, build, integration on every arch, and boot-test all green`, `exit=0`. Kernel unit suite: 713 passed, 0 failed.
- The verdict names head `a848e68` (the M5 commit); this evidence entry lands in the docs-only commit that follows, which is the only delta and touches no code.
- One cosmetic monitor warning during the run (`awk: fatal: cannot use gawk builtin 'load' as variable name` from the suite quiet-monitor line) did not affect the suite or the verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | first cargo xtask check run failed: the impl log written by the write tool lacked the final newline (check-style) | ENV-TRAP | one gate round-trip (~1 min)
M0 | M4's proof test as written (ping count 1) could never print Unreachable: the plan misstated the ip client's 2 s timeout against the ~3 s ARP give-up | PLAN-DEFECT | caught at M0 by design; one user question
M1 | the saturating-wrap test failed twice on first drafts: a wrong deadline constant, then pop_expired(u64::MAX) overflowing its own now+1 inside the test | TASK | two quick test-fix rounds
M2 | write-tool files lacked the final newline twice in the plan (impl log at M0, test files at M2); git add -A also staged the untracked M0 probe into the M2 commit, fixed by amend | ENV-TRAP | three gate round-trips and one force-push
