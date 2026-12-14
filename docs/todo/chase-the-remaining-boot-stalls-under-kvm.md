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
