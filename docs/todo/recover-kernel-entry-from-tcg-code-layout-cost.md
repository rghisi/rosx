---
priority: normal
date: 2026-12-10
trigger: docs/decisions/static-dispatch-lto.md changes (LTO reopened), a codegen-knob experiment (codegen-units, section order) runs for a different reason, or real hardware measurement becomes available for the x86_32 checklist
---

# Recover kernel-entry throughput from the TCG code-layout cost (M6 regression)

The M6 same-window A/B (`b6123d9`) shows every kernel-entry benchmark row down
11–30 % against P1 (`plans/static-dispatch-platform-impl.md`, M6 and Review
round 1). The PR #216 review round eliminated every named candidate by
measurement:

- the erased-context locator (P3): the P3-only head `0054c9d` runs at P1 speed;
- the per-step `SCHED_CTX`/`KERNEL_CTX` loads: hoisting them (`503b618`)
  recovers +13.5 % of the x86_64 `yield` deficit only and worsens x86_32
  `alloc` — not the cause (the hoist was kept as the best head);
- the one big inlined `handle_syscall::<P>` region: `#[inline(never)]` on the
  six domain handlers (`96358e9`) is neutral on both arches;
- the `ExecutionState` layout (`&'static C` vs the fat dyn pair): reverting the
  field to dyn (`8017501`) is materially worse on x86_64.

The TCG exec-log profile (QEMU 10.2.1, `-d nochain,in_asm,exec`, `bench yield`
through the harness, guest work from the translation records, op count anchored
on the syscall-entry handler's executions) shows M6 executes *less* guest work
per syscall operation than P1 — 37.5 vs 45.9 TB executions/op (−18 %) and 5,424
vs 5,823 guest bytes/op (−6.8 %) — while the wall benchmark says −20…−30 %.
The regression is therefore not executed guest instructions; it is the host-side
cost of the generic binary's code layout under TCG on this host (the executed
TB chains translate and link more expensively for the generic kernel's text
region: `handle_syscall::<Platform>` alone is 2 825 B of static text against
P1's 1 053 B). No claim is made about real hardware — that needs the x86_32
hardware checklist run.

Recovery levers, in cost order, none of which is P4's mask seam:

1. `codegen-units = 1` for the kernel release build — a pure codegen change,
   re-measure with the same-window A/B protocol (one boot disk, alternated
   kernels, controls rows inside ±2 %).
2. Reopen `docs/decisions/static-dispatch-lto.md` (LTO was rejected on size;
   the entry-cost finding is new input, but reopening it is a maintainer call).
3. Text-region ordering experiments (re-group the hot monomorphized entry set)
   — needs a linker-script or BOLT-class tool, most speculative.

Every recovery candidate must be re-measured with the same-window A/B plus the
exec-log profile (work/op must stay flat) before any performance claim.
