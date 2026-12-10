---
priority: normal
date: 2026-12-10
trigger: a static-dispatch plan milestone re-runs the M0 benchmark protocol (bench yield and the allocator suites per plans/static-dispatch-platform-impl.md) and an x86_32 row moves at or past 5 % against the M0 baseline, or an LTO decision lands (docs/decisions/static-dispatch-lto.md)
---

# Route the interrupt mask through a statically dispatched Cpu (P4, deferred at M0)

`plans/static-dispatch-platform.md` P4 routes `IrqCell::acquire`, `Drop for
IrqGuard` and `mask_interrupts()` off the `GUARD_CPU` `&'static dyn Cpu` hop.
M0 decided against running P4. The evidence and the open question, so the next
look does not start from zero:

- M0 measured a throwaway kernel whose `Scheduler` held a concrete
  `MlfqStrategy` instead of `Box<dyn SchedulingAlgorithm + Send>` (about nine
  vtable hops per `step`, five port hops left in). Same protocol as the M0
  baseline, three boots per arch, `bench yield` standalone, quiet-host gated:
  x86_32 +4.76 % (medians 297 890 → 312 076, the two three-run sets do not
  overlap; the guest timer quantises at ~76 ns/op, the gap is two quanta) and
  x86_64 −5.9 % (medians 409 600 → 385 505 — the same change, the opposite
  sign, so codegen layout confounds attribution on both arches).
- The mask path takes three `Cpu` hops per guard (`are_interrupts_enabled`,
  `disable_interrupts`, and `enable_interrupts` on drop). At the M0 sweep's
  x86_32 `alloc_cached` band (~2.82 M ops/s ≈ 354 ns/op, and the memory
  manager takes two mask sections per alloc-and-release), a ~17 ns per-hop
  estimate from the yield delta is arithmetic, not measurement: it could be
  several percent of the op or nothing, and the allocator rows of the
  probe-kernel sweep were the control that bounded it.
- P4's full reach needs the fallback link-time seam (unsafe baseline record)
  and LTO (`docs/decisions/static-dispatch-lto.md`), against the kernel's most
  safety-critical discipline (`[IRQGUARD]`, the mask-call gate). Sub-5 %
  unattributed benefit does not pay for that.

If the trigger fires, run P4 as its own plan: the M0 numbers here are the
baseline to compare against, and the Platform route (code inside `Kernel<P>`
takes `P::Cpu` statically; `GUARD_CPU` shrinks to the free-standing statics)
is the mechanism to try before the link-time seam.

**The trigger fired at M3** (`3d51f35`, see `plans/static-dispatch-platform-impl.md`):
the P1 sweep moved x86_32 `bench yield` +15.7 % (301 176 → 348 595) with the
x86_64 row +12.3 % in the same sign — the vtable-class cost is material and
the benchmark resolves it. P4 now awaits its own plan; the unsafe baseline
record and the `static-dispatch-lto` decision stay inside that plan.

**M6 addendum (`b6123d9`, P2+P3 landed), corrected by the PR #216 review round.** A
same-window three-kernel boot A/B showed kernel-entry rows regressed at M6 (`yield`
−25.4 % x86_64 / −13.7 % x86_32 against M0, every `alloc` row down 11–30 %, pure
user-space controls flat). The follow-up experiments (P3-only head `0054c9d`, the
cell-hoist head `503b618`, handler-outlining `96358e9`, dyn-Cpu `ExecutionState`
`8017501`, and a TCG exec-log profile — all in
`plans/static-dispatch-platform-impl.md`, Review round 1) eliminated all three
candidate causes and measured guest work per syscall op flat-to-lower at M6: more
executed guest work is not the cause, the cause itself stays unconfirmed (see
`docs/todo/recover-kernel-entry-regression.md`); the regression is not the mask seam
and not the named candidates. P4 therefore carries **no recovery duty**;
recovery lives in `docs/todo/recover-kernel-entry-regression.md`. P4
stays the mask seam, on its own plan.
