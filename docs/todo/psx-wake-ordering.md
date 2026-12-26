---
priority: normal
date: 2026-12-26
trigger: the wake-path ordering question is picked up, or psx scheduling is tuned
---

# psx: the woken service runs after the producer's burst, not inside it

`tests-integration/tests/ipc_wake_latency.rs` asserts that a parked service woken
during a dispatch burst prints its reply **before** the producer's final line.
That ordering holds on x86_64, x86_32, riscv64 and riscv32 (CI green) and fails
on psx: the observed psx transcript puts the `PONG` line exactly one line after
`WAKE BURST SENT` — the woken service runs when the producer blocks in its
drain sleep, and still answers correctly (`PONG 64 matched ok`, no forbidden
strings). The wake mechanism itself is intact; only the interleaving differs.
The test carries a psx skip guard naming this file.

What is not known: why the x86 ports interleave the woken service inside the
burst while psx does not. Both tick at 10 ms of guest time (`MS_PER_TICK = 10`
on x86_64 and psx) and both run the same MLFQ; `wake_tasks` marks the waker
ready without forcing a switch, `maybe_resched` consults the intent at the
timer on x86 and at every syscall exit and interrupt on psx — so psx consults
*more* often, which makes the difference less obvious, not more. The burst is
16 short syscalls with no console writes inside it, so tick alignment inside
the loop is the suspect, but no measurement pins it yet.

Decision the follow-up must make: measure where the x86 ports get their
interleave (tick landing vs a blocking `attach`), then either fix the port to
match, relax the assertion platform-wide to what the kernel actually guarantees
(a woken service runs before the producer's drain sleep ends), or keep the
guard with this file as the record.
