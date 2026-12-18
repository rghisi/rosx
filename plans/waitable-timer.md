# Waitable timer — `TimerStart` replaces `Sleep`, `ipd` is the first consumer

> **Status:** executed (2026-12-18). Written against `main@5b94486`; every milestone (M0, M1, M2, M3, M4, M5, V) is built and recorded in `plans/waitable-timer-impl.md`.
> **Origin:** a TCP client (`tcpd` over `ipd`, then a `telnet` app) needs a daemon that waits on IPC and on a deadline at the same time. User space cannot: `Syscall::sleep` blocks the whole task, and no syscall returns a timer future that a waitset can hold. `ipd` already suffers: its ARP retry and give-up deadlines run only when some other event wakes the loop.
> **Evidence base:** `kernel/src/kernel.rs:195` (`Kernel::sleep`), `kernel/src/future/mod.rs:60` (`TimeFuture`), `kernel/src/scheduler/timer.rs` (`TimerManager`), `kernel/src/scheduler/scheduler.rs:116` (`step` pops expired timers), `kernel/src/future/waitset_graph.rs:31` (`attach` accepts any non-waitset leaf), `kernel/src/syscall/{mod,futures,process,hosts}.rs`, `system/src/syscall_numbers.rs`, `usrlib/src/syscall.rs`, `apps/ipd/src/{main,stack,arp_cache}.rs`, `tests-integration/tests/{ip_inject,ip_slirp}.rs`, `arch/x86/*/src/interrupts.rs`, `docs/architecture/{syscall-edge,ipc-and-futures,network-and-ip}.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first. Run the `design-review` skill before you change the syscall edge.
> **Sibling plan:** `plans/future-cancel.md` adds `FutureCancel`. This plan does not need it: a started timer cannot be cancelled, so a stale timer fires and is ignored.

## Goal

A. `TimerStart(relative ms)` takes syscall number 1 and returns a future handle. The handle is a leaf future: `WaitFuture` consumes it and a waitset can hold it.
B. `Sleep` leaves the kernel. `usrlib` keeps `Syscall::sleep(ms)` as start plus `WaitFuture`, so the 51 call sites do not change.
C. `ipd` waits on a timer in its waitset, driven by a pure next-deadline query on the stack core. This is the first consumer and the proof the concept works.

Not changed: the wire of every `protocol/*` crate, new `unsafe`, the 486 floor, the timer queue and expiry path in `TimerManager` and `Scheduler::step`. `system` changes in one place: the name of syscall number 1 (`Sleep` becomes `TimerStart`) and its documented meaning. That is an ABI change in `system` and is approved by the maintainer for this plan.

## Today

- `SyscallNum::Sleep = 1` (`system/src/syscall_numbers.rs:5`) routes to `Domain::Process` (`kernel/src/syscall/mod.rs:32`). `process::handle` calls `ProcessHost::sleep(millis)`; `KernelProcessHost::sleep` calls `kernel().sleep(millis, current_group_owner())` (`hosts.rs:251`).
- `Kernel::sleep` (`kernel.rs:195`) registers a `TimeFuture` owned by the current task, calls `TimerManager::add_sleep(now, millis, handle)`, then `wait_future(handle)`. Registration failure returns `Err(())`.
- `TimeFuture` (`future/mod.rs:60`) is `{completed, owner}`. It carries no deadline. The deadline lives in `TimerManager`, a `BTreeMap<deadline_ms, Vec<FutureHandle>>`.
- `Scheduler::step` (`scheduler.rs:116`) calls `pop_expired(now)` on every step and `complete_timer_future` for each handle. That reaches `FutureRegistry::complete`, which stamps the future, wakes its waiters and runs the waitset cascade.
- `waitset_graph::attach` rejects only nested waitsets, unknown children and a full set (`WAITSET_CHILD_CAPACITY = 16`). A `TimeFuture` is a leaf, so it is attachable today; no syscall hands one out.
- Task death already sweeps timers: `lifecycle/adapters.rs:67` calls `TimerManager::discard_futures` for the futures a dying task owned.
- The tick is 100 Hz on both arches (`arch/x86/x86_64/src/interrupts.rs:16`, `arch/x86/x86_32/src/interrupts.rs:26`), so system time advances in 10 ms steps.
- `Syscall::sleep` has 51 call sites in `apps`, `usrlib`, `tests-integration` and `xtask` (`grep -rn "Syscall::sleep"`). Two of them are `usrlib/src/input.rs` and `usrlib/src/syscall.rs`.
- `ipd`'s main loop (`apps/ipd/src/main.rs:392`) waits on a waitset of the service accept and the NE2K message future, then calls `daemon.tick()` after each wake. `Stack::tick` (`stack.rs:201`) sends ARP retries and reports `Unreachable` for exhausted flights. With no frame and no request arriving, nothing wakes the loop, so retries and the give-up do not run.
- `ArpCache` (`arp_cache.rs`): `RESOLVE_RETRY_MS = 1000`, `RESOLVE_MAX_ATTEMPTS = 3`, `MAX_CONCURRENT_RESOLVES = 8`. `deadlines(now)` mutates flights and returns what is due; it has no "earliest deadline" query.

**Unverified:** (each settled at M0)
1. The real expiry granularity: `TimerStart(1)`, `(10)` and `(15)` as `Now()` deltas on both arches. Expectation: a multiple of 10 ms, plus up to one scheduler step.
2. A `TimeFuture` attached to a waitset completes it and wakes a blocked `WaitsetWait` end to end (the code path reads right; no test pins it).
3. `ip ping` of an unanswered on-link address makes no progress after the first ARP request on today's `ipd`, because nothing wakes the loop. Expectation: `ip ping` prints no `Destination Host Unreachable` within 10 s.
4. Which test medium leaves an on-link address unanswered: the `socket` multicast netdev used by `ip_inject` (no peers) or slirp (`ip_slirp`). Slirp may answer or ignore ARP for unused addresses; the multicast medium has no responder by construction.

## Design

### Syscall

`TimerStart` (number 1): `a1 = millis`. Returns a packed future handle, or `FutureCapacityExhausted` (`ErrorCode`, `0x0401`) when the registry has no free slot. The future is a `TimeFuture` owned by the calling task, registered under `current_group_owner()` exactly as `Kernel::sleep` does today, so group reclaim and the death sweep need no change.

- `TimerStart(0)` completes on the next scheduler step: `add_sleep` stores `now + 0`, and `pop_expired` splits at `now + 1`.
- The handle is consumed by `WaitFuture` (`out_ptr` ignored: a `TimeFuture` reports `Nothing`) or by `WaitsetWait` followed by `WaitFuture` on the child, the pattern every other leaf uses.
- Decode is pure (`syscall-edge.md`): any `millis` value is a valid request. The kernel adds with saturation so a huge delay cannot wrap the deadline (M1 checks `add_sleep`).

Routing: `TimerStart` moves from `Domain::Process` to `Domain::Futures`. `FuturesHost` gains `timer_start(millis) -> Option<FutureHandle>`; `KernelFuturesHost` forwards to `Kernel::timer_start(millis, current_group_owner())`. `Kernel::sleep` becomes `Kernel::timer_start`: register, `add_sleep`, return the handle without waiting. This follows the invariants "handle_syscall only routes", "the hosts.rs structs own the kernel() calls" and "a host trait names what its domain needs".

### `usrlib`

```text
Syscall::timer_start(ms: u64) -> Option<UserFutureHandle>   // raw syscall 1, from_token on the result
Syscall::sleep(ms: u64)                                      // timer_start(ms) then wait_future; on None, task_yield()
```

`sleep` keeps its signature. The registry-full fallback is a yield (no wait, no panic), the same degraded behaviour today's `Err(())` gets from the process host.

### Waiting on a timer

A daemon that waits on IPC and a deadline attaches the timer handle to its waitset with a tag, like any other child. A timer cannot be cancelled in this plan, so a daemon that needs an earlier deadline than the one armed arms a second timer and treats a stale firing as a no-op (compare `now` with the real deadline). The number of live timers is bounded by the daemon's own state; `ipd`'s bound is stated below.

### `ipd`

Stack core (pure, host-tested, `now_ms` injected):

- `ArpCache::next_deadline(&self) -> Option<u64>`: the earliest `flight.last_ms + RESOLVE_RETRY_MS` over live flights, `None` with no flights. It does not mutate and does not take `now`.
- `Stack::next_deadline(&self) -> Option<u64>`: forwards to the cache. If a later feature adds another timed state, this is the single place that merges them.

Daemon (`apps/ipd/src/main.rs`): the loop keeps the accept and NE2K receive futures across iterations as it does today, and adds a set of armed timers (`Vec<(UserFutureHandle, u64 deadline)>`):

1. After each wake, ask `stack.next_deadline()`. When there is a deadline and no armed timer covers it (no armed deadline `<=` it), start a timer for `deadline - now` (saturating at 0) and remember `(handle, deadline)`.
2. Attach each armed timer to the waitset under a `TIMER_TAG` (the waitset holds 16 children; `ipd` uses 2 plus at most `MAX_CONCURRENT_RESOLVES = 8` timers).
3. When the waitset reports a timer child, consume it with `wait_future`, drop it from the armed set, and run `daemon.tick()`.
4. The unconditional `daemon.tick()` after every other wake stays: ticking early is harmless because `ArpCache::deadlines` compares against `now`.

Why no cancel is needed here: every ARP deadline is "last attempt plus one second", so a new flight's deadline is never earlier than one already armed. The set bound of 8 holds because a timer is started only when no armed timer covers the deadline. If a timer fires after its flight was answered, `tick()` finds nothing due and the loop re-evaluates `next_deadline()`.

The `Syscall::sleep` calls on `ipd`'s error and retry branches stay: they pace a failing syscall and nothing else is waiting.

### Invariants this plan keeps

- Futures are notification-driven; nothing polls on the preemption cycle (`ipc-and-futures.md`). The timer is one more notification-driven leaf.
- The kernel stays the single authority on validity: the deadline is computed kernel-side from `get_system_time()`.
- Every clock reading enters the `ipd` stack core as a `now_ms` parameter (`network-and-ip.md`); `next_deadline` takes none because it reads stored timestamps only.
- No test-only production surface: `Syscall::timer_start` has a non-test caller (`sleep`, `ipd`); `next_deadline` has `ipd` as caller.
- Cost, stated per operation (checklist section 3): `TimerStart` is one registry `register` plus one `BTreeMap` entry, O(log timers); expiry is unchanged. `ArpCache::next_deadline` is O(flights), bounded by 8.

## Milestones

### M0 — pin the behaviour

Add tests that pass on the unchanged code and settle the **Unverified** items. Do not change production code.

1. Kernel unit test (`kernel/src/future/mod.rs` tests, beside the waitset tests): register a `TimeFuture`, attach it to a waitset, `complete` it through the registry, assert the waitset reports the child with its tag, and that a blocked `WaitsetWait` is woken. Settles item 2.
2. Kernel unit test for `TimerManager::add_sleep(now, 0, h)` then `pop_expired(now)`: returns `h` (the zero-delay claim).
3. Measure granularity on both arches (item 1): a temporary local app or shell script, not committed, printing `Now()` before and after `Syscall::sleep(1)`, `(10)`, `(15)`, ten samples each. Record the numbers and the arch in the evidence log; the plan's later claims quote them.
4. Run today's `ipd` against the proof scenario of M3 by hand (item 3) and record what `ip ping` prints and when. Decide the medium (item 4) and record why.

Gate: `cargo test -p kernel -- --test-threads=1` passes with the new tests; the evidence log holds the granularity table for both arches and the observed baseline of item 3.

### M1 — `TimerStart` on number 1, `Sleep` leaves the kernel

Run the `design-review` skill first.

1. `system/src/syscall_numbers.rs`: rename `Sleep` to `TimerStart` (number stays 1) in the enum, `TryFrom<usize>` and the round-trip test list.
2. `kernel/src/kernel.rs`: replace `sleep` with `timer_start(&mut self, millis, owner) -> Option<FutureHandle>`; move the exhaustion test (`sleep_reports_exhaustion_instead_of_panicking`) to the new name and shape.
3. `kernel/src/syscall/futures.rs`: add `Request::TimerStart { millis }`, the `FuturesHost::timer_start` method, decode, and handle (`handle.pack()` or `FutureCapacityExhausted.to_reg()`); unit tests with the fake host: success, exhaustion, `0` ms.
4. `kernel/src/syscall/process.rs` and `hosts.rs`: delete the `Sleep` request, the `ProcessHost::sleep` method, its fake and tests; add `KernelFuturesHost::timer_start`.
5. `kernel/src/syscall/mod.rs`: move the number to `Domain::Futures`; fix the dispatch test list.
6. `kernel/src/scheduler/timer.rs`: make the deadline add saturating; unit test the wrap case.
7. `usrlib/src/syscall.rs`: add `timer_start`; rewrite `sleep` as start plus `wait_future`, with the yield fallback.
8. Docs touched by this step only: the syscall table line in `docs/architecture/syscall-edge.md` (domain list) and `ipc-and-futures.md` (time future is now handed to user space).

Gate: `cargo xtask check` green; `cargo test -p kernel -- --test-threads=1` and `cargo test -p usrlib` pass; an integration case that boots to the shell prompt passes on both arches, because every app and daemon sleeps (`ROSX_ARCH=x86_32` for the second run; follow the `qemu-integration-debugging` skill). No `unsafe` count changes (the baseline in `xtask/style-baseline.txt` is untouched).

### M2 — a waitset waits on a timer end to end

Prove from user space what M0 proved in the kernel.

1. Extend the existing `waitset` demo app (`apps/waitset`) or add a case to it: attach two timers (for example 30 ms and 60 ms) and an IPC future to one waitset, assert the wake order by tag, consume each child.
2. An integration test runs the demo on both arches and asserts the order.

Gate: `cargo xtask check`; the new integration test passes on both arches.

### M3 — stack core: `next_deadline`

1. `apps/ipd/src/arp_cache.rs`: `next_deadline`, with host unit tests: no flights gives `None`; one flight gives `last_ms + RESOLVE_RETRY_MS`; two flights give the earlier; the value moves after `deadlines()` records a retry; the flight disappears after `learn` or exhaustion.
2. `apps/ipd/src/stack.rs`: `Stack::next_deadline` and a transcript test over `MockDevice`: `send_ip` to an unresolved neighbour, then assert `next_deadline`, `tick` at that time, the retry frame, the new deadline, and `Event::Unreachable` after the third attempt.

Gate: `cargo test -p ipd` (the host test target for the stack core; use the package name `cargo xtask check` reports) passes; `cargo xtask check` green.

### M4 — `ipd` loop on the timer, the proof test

1. Add the proof test first and run it against the M3 head. It fails, and the failure goes in the evidence log:
   `tests-integration/tests/ip_arp_retry.rs` (name may follow house style) on the medium chosen at M0: boot, `start_ipd`, `ip config` an address, `ip ping <unanswered on-link address> 2`, assert `Destination Host Unreachable` within `COMMAND_BUDGET`, and assert the elapsed time is between 2.5 s and 8 s (three attempts at one second plus the give-up second, plus scheduler granularity from M0).
   Count 2, not 1: M0 measured that the `ip` client waits `PING_TIMEOUT_MS = 2000` per sequence while the ARP give-up lands at about 3000 ms, so a count-1 ping exits before the `Unreachable` event can print; the second sequence's wait window (it starts about 2.4 s in, the send coalesces onto the live flight) covers the give-up. Approved by the maintainer 2026-12-17.
2. Refactor the `ipd` loop as designed above (armed timer set, `TIMER_TAG`, consume on fire, the unconditional tick kept).
3. Re-run the proof test: it passes. Run `ip_inject` and `ip_slirp` unchanged: they pass.
4. Both arches. x86_32 stays on the 486 floor: `u64` arithmetic only, no new atomics.

Gate: `cargo xtask check` green; `ip_arp_retry`, `ip_inject` and `ip_slirp` pass on x86_64 and with `ROSX_ARCH=x86_32`; the evidence log shows the red run before the refactor and the green run after.

### M5 — documentation

1. `docs/architecture/network-and-ip.md`: `ipd`'s loop waits on a timer, `Stack::next_deadline`, the ARP retry now runs without other traffic. Move the `ip_arp_retry` proof into the proofs sentence.
2. `docs/architecture/syscall-edge.md` and `ipc-and-futures.md`: final text for `TimerStart` and the waitable time future (replace M1's minimal edits with the full paragraph; one rule per invariant bullet).
3. Close `docs/decisions/timer-absolute-deadline-variant.md` only if the maintainer decides; otherwise leave it open.

Gate: `cargo xtask check` green; `grep -rn "Syscall::sleep(" docs` finds no stale claim that `Sleep` is a kernel syscall.

### V — merge evidence

`cargo xtask verify` through the `xtask-verify` skill on the final head. Record the verdict, head SHA, exit code and elapsed time in the evidence log. Run the `retro` step report.

## Out of scope

- `FutureCancel`: `plans/future-cancel.md`.
- Moving the other daemons' pacing sleeps onto timer waitsets: `docs/todo/daemons-pace-with-sleep-instead-of-a-timer-waitset.md`.
- An absolute-deadline timer: `docs/decisions/timer-absolute-deadline-variant.md` (open, default relative).
- Sub-tick timer resolution: the tick stays 100 Hz; M0 records the measured granularity and this plan promises no better.
- TCP, `tcpd` and the `telnet` app, which this plan prepares for.
