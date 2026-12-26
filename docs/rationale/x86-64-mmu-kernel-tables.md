# The x86_64-mmu kernel-owned page tables

## Why this is hard

`install_kernel_tables` swaps the running CPU's page-table root: it writes
CR3 while the kernel executes from the very addresses the new tables must
keep valid. A wrong root or a stale mapping faults the kernel in place,
with no recovery; a dropped write is caught by the read-back, because CR3
then still holds the loader's root.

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
lands — before the comparison runs and before the IDT is loaded (the port
installs its IDT in `Cpu::setup`, after this function). Such a fault has no
handler and resets the machine before `[MMU]` appears. The read-back
assertion reports only the failures that leave the kernel running: a CR3
value that differs from `root`, for example a write that did not occur —
then it panics naming both addresses.

## Evidence

A twin boot that reaches `[KERNEL] Starting` proves the mappings this
port uses before that line: a wrong root faults the machine long before
it. Wrong table content for a range not touched before that line would
fault later — the boot alone does not rule that out; the full twin
integration suite, running on these tables, and the shared
`fill_identity_map` cover the practical risk.
`the_twin_reports_its_tables_root_and_the_other_ports_skip` requires
`[MMU] tables root=` plus `[KERNEL] Starting`, and the read-back
assertion turns a dropped or skipped write into a panic.

## Status

verified
