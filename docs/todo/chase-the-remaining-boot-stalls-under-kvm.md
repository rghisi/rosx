---
priority: low
date: 2026-12-10
trigger: the x86_64 kernel is next run under KVM for anything other than the bench protocol, or KVM support becomes a goal
---

# Chase the remaining x86_64 boot stalls under KVM

After the LAPIC-calibration fix (`312d18c`, PR #216 review round 2) the x86_64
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
