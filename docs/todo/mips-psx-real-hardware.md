---
priority: low
date: 2026-12-23
trigger: a PlayStation and a way to load code on it are available
---

# Run the `psx` port on a PlayStation

Everything is verified on PCSX-Redux only. Settle the HI/LO hazard, `ll`/`sc` traps, the load path, and replace the emulator-only output port `0x1f802080`.

Three exception-path cases the pinned emulator never produces or cannot
run, all real-hardware only:

- An interrupt landing in a branch delay slot sets `Cause.BD` as a normal
  event. `exc_dispatch` now refuses `BD` only for non-interrupt codes (the
  rationale's rule is fault-scoped), so the tick is serviced instead of
  panicking — but returning re-executes the branch and its delay slot, and
  a user delay slot doing an MMIO write would run twice. The emulator
  delivers interrupts only at branch boundaries, so nothing here is
  testable without hardware.
- A user task runs with IE=0 from its first dispatch until its first
  syscall hands IE back (`docs/rationale/mips-psx-machine-seams.md`); a
  task that spins in that window cannot be preempted and stalls the single
  hart. Every roster app syscalls at entry or within its first loop
  iteration, so the suite never meets it.
- The trap epilogue's rfe-before-`jr $k1` window: on a real MIPS I CPU a
  pending interrupt taken between the two enters the same epilogue, which
  loads its own EPC — the address of the outer `jr $k1` — into `$k1`, and
  the outer jump loops onto itself. The fix that closes the window (rfe in
  the jump's delay slot, so the branch and its delay slot commit as one and
  the interrupt's EPC is the target) hangs the pinned emulator — the boot
  test times out after `[IPC Server] VFS`, while the committed order boots
  in 29 s. No carrier survives instead: the nested epilogue is the same
  code and overwrites any register or frame slot it writes, the nested
  frame overlaps the outer one after the `addiu`, and a shared static save
  area is ruled out by the frame-rides-stack rule. Settling this needs a
  real CPU or an emulator that runs the fixed order.
