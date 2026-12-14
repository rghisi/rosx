---
status: decided
date: 2026-12-12
revisit-when: a measurement puts the mask dispatch's vtable cost above floor on the allocator or yield rows, or a caller outside Kernel<P> needs a statically dispatched Cpu
---

# How the interrupt mask reaches `Cpu` without a vtable

## Question

`IrqCell`, `IrqGuard` and `mask_interrupts()` are called from non-generic statics, so they cannot take a type parameter. Which mechanism makes their `Cpu` calls static?

## Chosen

**Leave `GUARD_CPU` as `&'static dyn Cpu`.** Decided at S5 of `plans/static-dispatch-platform-v2.md` (2026-12-14), withdrawing the Platform route default on measurement.

The number: a throwaway probe kernel — the S4d-fixed head with the three mask calls (`are_interrupts_enabled`, `disable_interrupts`, `enable_interrupts`) replaced by semantically identical direct asm (`pushfq`/`pop` + test, `cli`, `sti`) behind `#[inline(always)]` helpers, with the `GUARD_CPU` cell read and `Option` branch kept and pinned — benched against the head over 3 alternating KVM rounds (`bench-x86_64-20261214-{012436,013023,013609,014159,014742,015330}.txt`; log `/tmp/opencode/s5-probe-bench.log`). 41 of 46 rows within floor; `yield shape=voluntary` and `alloc_churn` byte-identical medians (0.0 %); every alloc row exercising `MemoryManager::with_tiers`'s mask section within ±1.7 %. The only above-floor rows — five large `alloc_cached` sizes at +2.6 % against floors of 1.7–2.0 % — move *against* the seam-cost hypothesis (the statically dispatched build one grid step slower), the documented codegen-landscape coin-flip class (S3/1, S4a acceptances).

The structural reason the probe found nothing: `GUARD_CPU` holds exactly one leaked instance for the whole boot, so the vtable target is invariant and the indirect call predicts perfectly — the seam's cost is a handful of cycles per critical section, under this harness's floor. `mask_interrupts` sits on the allocator path (`with_tiers`) and the scheduler section, which is why the allocator and yield rows are the judging rows; they show no cost.

## Alternatives

- The Platform route (the M0 default): code inside `Kernel<P>` uses `P::Cpu` statically and `GUARD_CPU` shrinks to the free-standing statics that remain. Rejected: it needs the five non-generic static sections (mailbox_manager, kstatsd, future registry, scheduler, memory_manager) genericized or function-pointer-ized, leaves a `dyn` residue anyway, and the measurement shows no cost to recover.
- A link-time seam: the arch crate defines `extern "Rust"` symbols the kernel calls. Rejected: it needs `unsafe` tokens (an `unsafe` baseline record) and cannot inline without LTO (see `static-dispatch-lto` — no LTO); without LTO an extern call is no cheaper than the vtable call.
- Leave `GUARD_CPU` as `dyn` — **chosen**, on the numbers above.

## Consequences

Keeps `unsafe` minimal and the mask rule's allow-list unchanged — `irq_guard.rs` stays door 1 on it (the `dyn` calls are the seam itself, not a new forwarding body), and the `dyn_platform.rs` entry stays per its own amendment. The seam stays a design smell by the plan's own word — accepted, because the smell's price measures at zero on the rows that judge it. If a future caller outside `Kernel<P>` needs a static `Cpu`, that caller gets its own mechanism; `GUARD_CPU` does not become the vehicle. Re-created from the PR #216 text; decided with the S5 probe.