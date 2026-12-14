---
priority: high
date: 2026-12-13
trigger: any full-suite or verify run on a fast idle KVM host, which is the normal local condition
---

# The two-step prompt wait in the QEMU harness races the guest

## Today

`run()`-style helpers (`tests-integration/tests/vfs_hdd_flow.rs`,
`fat_partition_flow.rs`, and any test copying the pattern) do:

1. `expect_output_since(mark, needle)` — returns as soon as the needle is in the buffer;
2. `let after = session.mark();` then `expect_output_since(after, "rose>")`.

`SharedOutput::wait_for_since` wakes on every `push`. When the guest emits the command
output and the following prompt in one UART chunk — the normal case on an idle KVM host,
where both appear within microseconds — the buffer already contains the prompt when step 2
takes its mark, so the prompt wait can never see it and the test times out after 60 s with
an empty tail. The guest is alive and idle at the prompt; the harness waits for output that
has already passed. This is the mechanism behind the catalogued "zero echo" / disk-session
timeout family (`plans/integration-flakiness-assessment-2026-11-20.md`), and it fires at
roughly one session in five on this host regardless of kernel (measured 2026-12-13:
`fat_partition_flow` failed 2/6 on the S1 kernel and 1/6 on the S2 kernel, same signature;
a full-session dump of one failure ends at a healthy `rose> ` prompt).

Older runs escaped it more often because slower guests (TCG, loaded hosts) emit the prompt
in a later chunk than the command output.

## Fix direction

Make the second wait start **after the needle**, not after the wake: have
`SharedOutput::wait_for_since` (or a needle-specific variant) return the buffer position
where the match ended, and let `QemuSession` expose an expect that returns that position so
callers can chain waits without re-marking. Alternatively, have `QemuSession` grow a
`run_command(command, needle)` that owns the whole sequence. The wait API is used by every
session test, so the change wants its own review and both-arch suite runs.

## Done when

`fat_partition_flow` and `vfs_hdd_flow` pass 10/10 consecutive runs on an idle KVM host,
and a full `cargo xtask test` goes green without a retry on the first attempt.