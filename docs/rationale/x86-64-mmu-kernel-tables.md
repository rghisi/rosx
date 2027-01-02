# The x86_64-mmu kernel-owned page tables

## Why this is hard

`install_kernel_tables` swaps the running CPU's page-table root while the kernel
executes from addresses the new tables must keep valid. A wrong root or stale
mapping faults the kernel in place, with no recovery. The table region is cut
from a usable block before allocator bootstrap so the allocator cannot hand out
memory that the CPU is using for page tables.

## Invariants relied on

- The twin refuses a boot map with dropped regions through
  `ensure_complete_memory_map`; it does not derive a smaller ceiling from a
  truncated block list. `reserve_table_region` chooses the largest free block,
  aligns the region down to 4 KiB, and shrinks or removes that block before
  `kernel::bootstrap`.
- The pure builder in `x86_64-generic` reuses the boot loader's table constants
  and entry constructors. Six base tables are followed by one 4 KiB leaf table
  for each mapped 2 MiB chunk; the leaf count is capped at 2048 tables (8 MiB).
- PML4 entries 0 and 256 alias the same PDPT. RAM-range entries become 4 KiB
  leaves, page 0 is absent, and addresses above the mapped RAM range retain the
  loader's 2 MiB pages, including the APIC range.
- Linker symbols delimit `.text` and `.rodata`; their pages lose `WRITABLE`, and
  `CR0.WP` is set after CR3 is loaded and read back. `.data`, `.got`, and `.bss`
  remain writable.
- Interrupts are off during table construction and the root switch (`boot.S`'s
  `cli`; nothing enables them until `Cpu::setup`).

## What breaks if changed

A root that is not the reserved region's physical address, or a region that is
not page-aligned, makes instruction fetch fault when CR3 is written. Building
the tables through the wrong virtual address can also corrupt memory before the
read-back runs. Reserving after bootstrap would let the allocator return the
same pages to a task. Clearing `WRITABLE` without setting `CR0.WP` would leave
ring-0 writes to `.text` and `.rodata` allowed.

## Evidence

`cargo test -p x86_64-generic -- --test-threads=1` passes seven host tests:
five for leaf conversion, high huge-page preservation, null/read-only entries,
and validation, plus two for dropped boot maps. The M2 `fault_probe` run passes `null`, `text`, and `high` in separate
real-twin VMs with their expected vector-14 reports; M4 requires app-classified
cases to end the program and return to the shell, while kernel-classified cases halt.
`m2-free-memory-repin` passes after measuring settled free memory at 127,450 KiB
and updating the twin pin. The `faultprb rodata` case writes to the measured
address supplied by the integration harness from the `rodata_start` symbol in
`ROSX_KERNEL_ELF`, and requires the resulting write fault. The harness also
checks that the symbol is beyond `text_end`, so a layout shift cannot silently
turn the case into a `.text` probe. The complete twin suite is recorded in the
plan's implementation log.

## Status

verified in QEMU; unverified on hardware
