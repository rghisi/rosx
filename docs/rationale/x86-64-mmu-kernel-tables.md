# The x86_64-mmu kernel-owned page tables

## Why this is hard

`install_kernel_tables` swaps the running CPU's page-table root: it writes
CR3 while the kernel executes from the very addresses the new tables must
keep valid. A wrong root or a stale mapping faults the kernel with no
recovery, and the read-back is the only proof the write took.

## Invariants relied on

- The tables are a page-aligned static set in `.bss` (six tables, 24 KiB),
  filled by `rosx_boot_common::pagetable::fill_identity_map` — the same
  function stage2 uses — so the mappings equal the loader's by construction:
  identity over 0..4 GiB plus the `0xFFFF_8000_0000_0000` window alias.
- The physical base is the virtual address minus the linker window offset
  `0xFFFF_8000_0000_0000`; the kernel image sits inside the first 4 GiB.
- The tables live inside the kernel image, below `kernel_phys_end`, so the
  usable-block clip at `kernel_end` keeps them out of `FlatMemory`.
- Interrupts are off at the load (boot.S's `cli`; nothing enables them
  until `Cpu::setup`), so no context can run on the old root mid-swap.

## What breaks if changed

A root that is not the table set's physical address, or a table set that is
not page-aligned, makes every instruction fetch fault the moment the write
lands. The read-back assertion turns a silent bad swap into a panic naming
both addresses.

## Evidence

`the_twin_reports_its_tables_root_and_the_other_ports_skip` boots the twin
and requires `[MMU] tables root=` plus `[KERNEL] Starting`; the kernel's
own read-back assertion fails the boot if CR3 does not hold the loaded
root. The full twin integration suite runs on these tables in CI and
locally.

## Status

verified
