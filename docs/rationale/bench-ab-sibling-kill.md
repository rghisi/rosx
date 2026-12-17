# Killing a detached bench-ab round's whole process tree

## Why this is hard

A bench-ab round spawns each kernel as a `cargo test` child. When one child
fails, the sibling must not keep running: its test binary holds a QEMU boot
session and a copy of the boot disk. `Child::kill` signals only the direct
child — `cargo` — while the test binary and QEMU are its descendants and
survive as orphans, burning a core and holding the disk until their own
budgets expire minutes later. std offers no way to signal a process group,
so the fix reaches for `libc::killpg`.

The same detachment bites on Ctrl-C: `process_group(0)` moves the rounds
out of the terminal's foreground group, so SIGINT reaches bench-ab alone
and an interrupted run would leave QEMU alive for the rest of its round.
bench-ab therefore installs a SIGINT handler (`forward_sigint_to_live_rounds`)
that forwards the interrupt to every live round's group — the pids are
tracked in `LIVE_ROUND_PIDS` between spawn and wait — then restores the
default disposition and re-raises, so bench-ab dies of the signal itself.
The handler runs in signal context: only `killpg`, the atomic loads and
`raise` appear in it, and `process::exit` is deliberately kept out.

## Invariants relied on

- `spawn_bench_round` spawns every round with `process_group(0)`, so each
  `cargo` child leads its own process group and every descendant it spawns —
  the test binary, QEMU — inherits that group id; nothing in the chain calls
  `setpgid` or `setsid` on itself.
- The signal is `SIGKILL`: the sibling is being abandoned mid-run, and a
  graceful shutdown would have to survive a half-finished QEMU session.
- `killpg` on a dead or reaped group fails with `ESRCH`; the result is
  ignored because the goal — nothing of the sibling survives — already holds.
- The failing child itself needs no group kill: `wait_with_output` returned,
  so its `cargo` exited, and `cargo` exits only after its test binary (and
  with it the QEMU session's `Drop`) is done.

## What breaks if changed

Removing `process_group(0)` makes `killpg` signal bench-ab's own group —
catastrophic. Signalling only the direct child (the old `Child::kill`)
re-introduces the orphan QEMU. Replacing `SIGKILL` with a graceful signal
leaves QEMU to clean up a session the test binary can no longer drive.
Removing the SIGINT forwarder (or installing it after the first spawn)
re-introduces the detached-QEMU orphan on Ctrl-C; calling anything in the
handler that is not async-signal-safe (notably `process::exit`) makes the
interrupt path undefined behaviour.

## Evidence

PR #227 review round 1 (required finding on `xtask/src/bench_ab.rs`): the
orphan was reproduced by design reasoning — `Child::kill` ends only `cargo`
— and the fix is pinned by the review-reply run in
`plans/bench-ab-wall-time-impl.md`: with a corrupted boot disk both children
fail, the sibling is killed mid-boot, and no `qemu-system-x86_64` process
survives bench-ab's exit.

## Status

verified on the Linux host of PR #227; the group semantics are POSIX.
