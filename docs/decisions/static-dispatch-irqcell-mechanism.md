---
status: open
date: 2026-12-10
revisit-when: P4 of plans/static-dispatch-platform.md starts, or M0 shows no measurable vtable cost on the allocator or yield benchmarks
---

# How the interrupt mask reaches `Cpu` without a vtable

## Question
`IrqCell`, `IrqGuard` and `mask_interrupts()` are called from non-generic statics, so they cannot take a type parameter. Which mechanism makes their `Cpu` calls static?

## Chosen
The Platform route: code inside `Kernel<P>` uses `P::Cpu` statically and `GUARD_CPU` shrinks to the free-standing statics that remain.

## Alternatives
- A link-time seam: the arch crate defines `extern "Rust"` symbols the kernel calls. It needs `unsafe` tokens (an `unsafe` baseline record) and cannot inline without LTO (see `static-dispatch-lto`).
- Leave `GUARD_CPU` as `dyn` if M0 shows no measurable cost.

## Consequences
Keeps `unsafe` minimal. May leave a small `dyn` residue in free statics.
