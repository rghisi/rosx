---
status: decided
date: 2026-12-27
revisit-when: a third riscv port appears, or the module split with `riscv-generic` changes
supersedes: riscv32-copies-riscv64-before-extracting.md
---

# `riscv-generic-kernel` is the shared kernel crate of the riscv ports

This record supersedes `riscv32-copies-riscv64-before-extracting.md` and
`riscv32-time-is-per-port-32-bit-atomics.md` (the front-matter key names one target;
both records point back here).

## Question

Where does the width-independent kernel code of the riscv64 and riscv32 ports live?

## Chosen

A new crate, `arch/riscv/riscv-generic-kernel`, depending on `kernel` and
`riscv-generic`; both ports depend on it and nothing else does. RISC-V gets two
family-shared crates, split by who may link them: `riscv-generic` keeps the machine
primitives (FDT, SBI, CSR, PLIC, tick, memmap, virt — no `kernel` dependency; the
`ansi-input` crate is a separate crate at the repository root),
`riscv-generic-kernel` holds the kernel-side code (board facts, PLIC controller, ELF
arch, clock, timer wiring, CPU, trap, boot). The ports keep their assembly (`boot.S`,
`context_switching.S`, `trap.S` via `global_asm!`), their `Platform` impls and their
`kernel_phys_end` linker symbol; `kernel_main` receives the image end as a number, so
the shared crate's host build references no linker symbol. `AGENTS.md` asks for one
`<family>-generic` crate; this is the documented exception. The rename of `riscv-generic`
to `riscv-generic-user` is tracked in `docs/todo/riscv-generic-rename-to-riscv-generic-user.md`.

## Alternatives

- Fold the kernel-side code into `riscv-generic`: rejected — it would drag the `kernel`
  dependency into the crate `uartd` links against, blurring who may link
  what (the rename todo sorts the modules if that ever changes).
- Keep the duplication until a third port forces the issue: rejected — the extraction
  plan (`plans/riscv-generic-kernel.md`) had already been agreed when riscv32 passed its
  suite; the two unsafe baselines and the drifted docs were the cost of waiting.

## Consequences

One copy of the clock, the timer wiring, the trap dispatch, the CPU trait impl and the
boot sequence, host-tested where a host test is possible; the unsafe baselines moved
with records (`docs/decisions/gate-baseline-unsafe-raised-2026-12-27*.md`) and the
three-crate total (`riscv-generic-kernel`, `riscv32`, `riscv64`) fell 36 -> 20 (base:
18 + 18 + 0; head: 2 + 2 + 16). The two superseded records' choices (copy-then-extract;
per-port 32-bit atomics) are history: the shared `Clock` uses two `AtomicU32` words on
both widths.
