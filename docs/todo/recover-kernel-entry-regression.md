---
priority: normal
date: 2026-12-10
trigger: docs/decisions/static-dispatch-lto.md changes (LTO reopened), a codegen-knob experiment (codegen-units, section order) runs for a different reason, or real hardware measurement becomes available for the x86_32 checklist
---

# Recover kernel-entry throughput lost to the P2 genericization (M6 regression)

The M6 same-window A/B (`b6123d9`) shows every kernel-entry benchmark row down
11–30 % against P1 (`plans/static-dispatch-platform-impl.md`, M6 and Review
round 1). The PR #216 reviews eliminated candidates by measurement:

- the erased-context locator (P3): the P3-only head `0054c9d` runs at P1 speed;
- the per-step `SCHED_CTX`/`KERNEL_CTX` loads: hoisting them (`503b618`)
  recovers +13.5 % of the x86_64 `yield` deficit only and worsens x86_32
  `alloc` — not the cause (the hoist was kept on design grounds, not for its
  deltas);
- the one big inlined `handle_syscall::<P>` region: `#[inline(never)]` on the
  six domain handlers (`96358e9`) is neutral on both arches;
- the `ExecutionState` layout (`&'static C` vs the fat dyn pair): reverting the
  field to dyn (`8017501`) is materially worse on x86_64.

**What is measured.** More executed guest work is not the cause. The TCG
exec-log profile (QEMU 10.2.1, `-d nochain,in_asm,exec`, `bench yield`, op
count anchored on the syscall-entry handler's executions — method and rerun
commands in `xtask/tcgprof/README.md`) shows M6 executing *less* guest work per
syscall operation than P1: 37.5 vs 45.9 TB executions/op (−18 %) and 5,424 vs
5,823 guest bytes/op (−6.8 %). The KVM A/B (`xtask/tcgprof/` shim with
`ROSX_QEMU_ACCEL=kvm`, five kernels in one quiet session, PR #216 impl log
Review round 2) does not reproduce the regression: the M6-vs-P1 `yield` gap
collapses from −20…−34 % under TCG to −10.7 %, which sits at the KVM bench
noise floor (1 ms `elapsed_ms` quantization; pure-user controls spread 12.5 %
and M0 itself reads −7.4 % against P1 inside it). Running any kernel under
KVM needs the LAPIC-calibration fix `312d18c` (the old calibration only works
on TCG; see `docs/rationale/pit-lapic-calibration.md`).

**What is not established.** The cause is unconfirmed. The residual wall delta
is consistent with a host-side code-layout/translation cost under TCG on this
host — the executed TB chains translate and link more expensively for the
generic kernel's text region (`handle_syscall::<Platform>` alone is 2 825 B of
static text against P1's 1 053 B) — and the KVM result is evidence consistent
with that hypothesis (native execution shows no measurable gap), but it is a
**hypothesis, not a demonstrated mechanism**; neither the exec-log profile nor
the KVM run identifies what in TCG costs the time, and the KVM floor cannot
exclude a ≤10 % effect on KVM. No claim is made about real hardware — that
needs the x86_32 hardware checklist run.

**Coverage limit.** The ablations tested only two of the P2 genericization's
parts. `ProductionWiring<P>`, `KernelContextSwitcher<P>`, `TaskFactory<E>` and
the generic hosts are untested candidates.

Recovery levers, in cost order, none of which is P4's mask seam:

1. `codegen-units = 1` for the kernel release build — a pure codegen change,
   re-measure with the same-window A/B protocol (one boot disk, alternated
   kernels, controls rows inside ±2 %).
2. Reopen `docs/decisions/static-dispatch-lto.md` (LTO was rejected on size;
   the entry-cost finding is new input, but reopening it is a maintainer call).
3. Text-region ordering experiments (re-group the hot monomorphized entry set)
   — needs a linker-script or BOLT-class tool, most speculative.
4. Ablate the untested P2 parts above, one commit per part, same-window A/B.

Every recovery candidate must be re-measured with the same-window A/B plus the
exec-log profile (work/op must stay flat) before any performance claim.
