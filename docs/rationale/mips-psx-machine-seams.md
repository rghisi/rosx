# The MIPS I PlayStation machine seams

## Why this is hard
Three seams in `arch/mips/psx` cross from Rust into the machine with no safe Rust
equivalent: the hardware register window the pinned emulator fixes at
`0x1f80_0000` (RAM_SIZE at `0x1f801060`, the debug port at `0x1f802080`, the exit
port at `0x1f802082`), the RAM window itself at `0x8000_0000` whose real size is
only observable by aliasing, and — from M2 — the exception vector and the CPU
control registers. Each needs `unsafe` at exactly one point.

## Invariants relied on
- The register addresses are the pinned PCSX-Redux (`b9df8e0d`) machine's, not
  silicon's: the debug and exit ports are emulator inventions, and the claim
  "output works" is an emulator claim only. Nothing in `kernel/` may name them.
- The RAM size is never read from RAM_SIZE: the register reads the same under
  2 MiB and 8 MiB. The size comes from the aliasing probe, which writes sentinels
  above the base, reads the base back, and restores every word it touched. A hit
  at a step names the size; no hit is the emulator's maximum, because its
  `ramSize()` is only ever 2 MiB (mirrored over the whole window) or the 8 MiB
  the `-8mb` setting grants.
- The probe never touches `RAM_BASE + 8 MiB`: that page is outside the mapped
  window, and a write there is a bus error on silicon and undefined on the
  emulator.
- Volatile accesses only: the window is device and shared state, and the compiler
  must not merge, reorder or drop a probe word (`docs/rationale/mmio-window-volatile-access.md`
  is the user-side counterpart).

## What breaks if changed
Reading the size from RAM_SIZE instead of probing reports 2 MiB as 8 MiB (or the
reverse) and the kernel then writes RAM that does not exist. Dropping the restore
leaves sentinels in words the firmware or a later kernel owns. Widening the probe
to `RAM_BASE + 8 MiB` writes an unmapped page. Replacing a volatile with a plain
access lets the probe's read-back be served from a cached earlier value, and the
aliasing goes unseen.

## Evidence
M1's gate runs `cargo xtask run psx` on the pinned emulator: with `-8mb` the probe
reports 8 MiB, and the same image run without `-8mb` reports 2 MiB (the mirrored
window aliases the 2 MiB step onto the base). The banner reaches the host console
through the debug port and the guest exits through the exit port, both proven by
the M0 spikes on the same pin.

## Status
verified
