---
status: open
date: 2026-12-19
revisit-when: the SBI TIME call shows up in a profile, or a target without OpenSBI timer support is chosen (then `stimecmp` through Sstc)
---

# The riscv64 tick is the SBI timer, not Sstc

## Question

How does the riscv64 port generate its 100 Hz tick?

## Chosen

SBI TIME re-armed from the S-timer interrupt, 10 ms per tick, matching `TICK_RATE_HZ` on x86. Sstc is present on the QEMU CPU (`time,sstc`) but SBI works on every OpenSBI platform.

The re-arm advances the previous deadline by `timebase/100` rather than reading the clock: a deadline computed as `rdtime + delta` makes every period the tick *plus* the trap-and-re-arm latency, and that latency accumulates into a slow `SYSTEM_TIME_MS`. The absolute-deadline form keeps the average period at the tick; a deadline that falls behind the clock (a long halt, a debug pause) resyncs to `rdtime + delta` instead of firing in a catch-up burst.

## Alternatives

- Sstc `stimecmp` writes: fewer traps, but not present on every target and bypasses the firmware.
- Reading `rdtime` for `get_system_time`: finer time, but the waitable timer already rounds to the tick (`plans/waitable-timer.md`).

## Consequences

Timer resolution is the tick, as on x86; `get_system_time` counts ticks.

## Revisit (2026-12-25, M4 of `plans/riscv32-virt-port.md`)

The riscv32 port inherits this choice with the 32-bit shapes the question did not have: the deadline splits across `a0` (low) and `a1` (high) on the SBI TIME ecall, the clock read is `timeh`/`time` with a high-word retry, and the port's deadline and clock state are high/low `AtomicU32` words — `AtomicU64` fails `check-style` under `arch/riscv/riscv32/`. The re-arm-from-previous-deadline rule and the resync behaviour are byte-for-byte the same policy, with the arithmetic in the shared `riscv_generic::tick`. The revisit trigger stands unchanged.
