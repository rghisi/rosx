---
status: open
date: 2026-12-23
revisit-when: the riscv-generic extraction is planned, or a third riscv port needs 64-bit time
---

# riscv32 keeps its 64-bit time in 32-bit atomics inside the port

## Question

How does a port with no 64-bit atomics hold the system time and the timer deadline?

## Chosen

Per port. `arch/riscv/riscv32/src/interrupts.rs` keeps the tick state in `AtomicU32` words read with a high-low-high retry; the pure carry and wrap arithmetic lives in `riscv-generic` so host tests cover it; `read_time` and `set_timer` get 32-bit variants there because they are register-width facts.

## Alternatives

- A shared `Monotonic` type in `riscv-generic` used by both ports: deferred to the extraction refactor.
- A critical section around plain `u64`s: the kernel's only lock is IF=0 and the reader may run outside it.

## Consequences

The riscv64 port keeps its `AtomicU64`s untouched until the refactor.
