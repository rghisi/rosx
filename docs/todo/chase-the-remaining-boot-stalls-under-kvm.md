---
priority: low
date: 2026-12-10
trigger: the x86_64 kernel is next run under KVM for anything other than the bench protocol, or KVM support becomes a goal
---

# Chase the remaining x86_64 boot stalls under KVM

After the LAPIC-calibration fix (`312d18c`) the x86_64
kernel boots and benches under `-accel kvm`, but three ~2–3 s gaps remain in
the boot stream: after `PS2KEYBOARD ready` (before starting `/srv/pcid`),
around the ne2kd probe/exit, and at the `/bin/shell` handover. TCG shows the
same sequence with ~0.05 s gaps. Boot completes (20 s vs 1.5 s), the shell is
usable and bench rows are unaffected, so the review's KVM A/B did not need
this. Candidates not yet tested: keyboard-controller (i8042) wait paths, the
kvm_pit behaviour of any remaining ch2/speaker users, and blocking-wake races
that TCG's uniform slowness hides. Reproduce with the timestamped debugcon
stream method of PR #216 round 2 (boot line timestamps on `-accel kvm` vs
`-accel tcg`).

2026-12-13 addendum: a harder manifestation — under a default-accel (kvm)
`cargo xtask verify` on the PR #223 fix branch (suite log
`target/suite-logs/fix-verify.log`, head since rewritten by rebase),
`fat_partition_mounts_by_autodetection_and_survives_reboot` timed out after
60 s waiting for `rose>` with no output after the mark and no kernel panic
in the log; the same test passed in isolation 8 s later and twice in the
pre-fix v-merge run of PR #220. A full stall past the mark, not just a gap:
worth catching with the same timestamped-debugcon method when chased.

2026-12-23 addendum (PR #246 merge evidence): after merging main (#243
`1d95752`, #244 `df3eca8`) into the memory-purpose branch, two local
`cargo xtask verify` runs each stalled a different data-disk integration
test — x86_32 `slices_are_first_class_devices_on_a_partitioned_disk`
(`verify-merged`), then x86_64 `a_corrupt_partition_table_exposes_the_whole_drive_for_rescue`
(`verify-merged2`) — same signature as the 2026-12-13 addendum: 60 s timeout
after the mark, no output after the mark, guest halted in HLT, no panic.
Same host, QEMU 10.2.1, stalls under kvm and tcg alike, so this is not
kvm-only. Isolated reruns passed.

2026-12-23 CI addendum (PR #245): run 51426296009 (head `92b07ede`)
attempt 1, job 158907387457, `Integration Tests (x86_32)` —
`slices_are_first_class_devices_on_a_partitioned_disk` timed out after
60 s waiting for `rose>` after mark 3441: the same case as the local
addendum above, the same signature, now in CI. No rerun existed when
this was written.

CI is not immune either: run 51361608657 (head `261e918`) attempt 1 failed
in `Integration Tests (riscv64)`, job 158683066843 — test
`shell_background_cases_share_one_session` panicked with RESET FAILURE in
group `shell_background`, after case
`a_panicking_background_job_is_reported_at_a_later_prompt`: `ps` printed
no table. The rerun of the failed job (attempt 2) passed. Review round 4
data, cloud container, QEMU 8.2.2, no KVM, 15 runs per tree: the merged
head passed 15/15 while main at `df3eca8` failed 1 of 15 — `ps` silent for
30 s. Main can show a similar stall; whether it is the same cause is
unconfirmed.

The per-tree rates once suggested a branch difference (`partitioned_hdd_flow`
4 of 10 stalled on the branch, 0 of 8 on main), but a strict alternate-order
experiment — 10 rounds, branch and main alternating, 20 runs — passed 20/20
with no stall, and the difference did not reproduce. The stalls appear as
time-clustered bursts on this host and the cause is unknown. Untested
candidate directions: #243's fallible `UserMemory` copy path, #244's
fourth-argument syscall edge, or host timing effects alone.

To repeat the alternate-order experiment: two worktrees, the merged branch
head (e.g. `6e11533`) and `df3eca8`, each built with `cargo xtask build
x86_32`; then, per round, in each tree in turn run
`ROSX_ARCH=x86_32 ROSX_KERNEL_ELF=<tree>/target/rosx-i486/release/rosx-x86_32
cargo test -p tests-integration --test partitioned_hdd_flow --
--test-threads=1` — the accelerator is the QEMU default, kvm, via
`/dev/kvm`; 10 rounds gives 20 runs. The run that produced 20/20 finished
in 10 s per pass and never stalled.
