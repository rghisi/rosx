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
Isolated reruns passed. Same host, QEMU 10.2.1, stalls under kvm and tcg
alike, so this is not kvm-only. Rates per test, small samples:
x86_64 `expose_corrupt_hdd` — `61e4363` (pre-#243) 5/5 pass, `df3eca8`
3/5 with two ~64 s stalls, the merged branch 6/6. x86_32
`partitioned_hdd_flow` — the merged branch stalled 4 of 10 runs (three in
one window), pure `df3eca8` 8/8, the pre-merge head's full verify clean.
CI is green on x86_32 for both `df3eca8` and the merged head. The stall
rate correlates with post-#243 kernel content on this host (the pre-#243
kernel passed inside a window where main stalled) but the samples are too
small to prove it, and the CI QEMU never reproduces it. Candidates: #243's
fallible `UserMemory` copy path or #244's fourth-argument syscall edge
changing the timing of the data-disk IPC flows.
