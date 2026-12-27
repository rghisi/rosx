---
priority: low
date: 2026-12-23
trigger: a PlayStation and a way to load code on it are available
---

# Run the `psx` port on a PlayStation

Everything is verified on PCSX-Redux only. Settle the HI/LO hazard, `ll`/`sc` traps, the load path, and replace the emulator-only output port `0x1f802080`.

One exception-path case the pinned emulator never produces, real-hardware
only:

- An interrupt landing in a branch delay slot sets `Cause.BD` as a normal
  event. `exc_dispatch` now refuses `BD` only for non-interrupt codes (the
  rationale's rule is fault-scoped), so the tick is serviced instead of
  panicking — but returning re-executes the branch and its delay slot. The
  emulator delivers interrupts only at branch boundaries, so nothing here is
  testable without hardware.
