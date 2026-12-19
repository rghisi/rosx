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

## Alternatives

- Sstc `stimecmp` writes: fewer traps, but not present on every target and bypasses the firmware.
- Reading `rdtime` for `get_system_time`: finer time, but the waitable timer already rounds to the tick (`plans/waitable-timer.md`).

## Consequences

Timer resolution is the tick, as on x86; `get_system_time` counts ticks.
