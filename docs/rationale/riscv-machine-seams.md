# The riscv64 machine seams

## Why this is hard
Three seams in `arch/riscv/riscv-generic` cross from Rust into the machine with no safe
Rust equivalent: the SBI `ecall` (firmware calls use the RISC-V call ABI, not Rust's),
the supervisor CSR accessors (a CSR address is an instruction immediate, so no function
can take one at runtime), and the PLIC register frame (device registers are MMIO at a
board-fixed physical address). Each needs `unsafe` at exactly one point.

## Invariants relied on
- `sbi::ecall` is reached only through the typed wrappers (`console_putchar`,
  `set_timer`, `shutdown`); the register contract (`a7` extension, `a6` function,
  `a0..a1` arguments, error in `a0`, value in `a1`) is the SBI call ABI and nothing else
  may read those registers across the block. The console wrapper names the *classic*
  legacy extension (EID `1`): OpenSBI v1.8 on QEMU 10.2.1 answers the legacy DBCN
  extension (EID `0x10`) with `SBI_ERR_NOT_SUPPORTED` and prints nothing, so the
  classic EID is the one this platform's firmware actually serves.
- `csr`'s macro generates one accessor pair per address from CSR *names* (LLVM rejects
  hex CSR operands in inline asm), so every generated function touches exactly one
  supervisor CSR; the M-mode CSRs are unreachable from S-mode and are never named here.
  `scause` and `stval` get a read-only macro because they carry no meaningful S-mode
  write; `time` is the one read-only counter (`read_time`, safe by firmware delegation).
- `fdt::parse` never allocates: it runs before the memory bootstrap, while the
  kernel's global allocator is still un-backed, so its reserved-region and SoC-device
  lists are fixed-capacity arrays with explicit overflow errors.
- `plic`'s pointer is only ever formed from the board's fixed base (`virt.rs` at M5) and
  offsets computed from constants bounded by `MAX_SOURCES`/`MAX_CONTEXTS`; every public
  method checks its source and context before touching a register, and the register
  frame is a whole 4-byte-aligned MMIO window, so no access leaves the frame.

## What breaks if changed
Dropping the argument registers or reordering them in `ecall` silently calls the wrong
firmware function. Moving the console wrapper to an extension ID the firmware does not
serve is silent too: the ecall returns, the character vanishes, and boot looks dead.
Hand-writing a CSR accessor with a runtime address does not assemble; deleting the
macro's `concat!`/`stringify!` trick breaks the immediate requirement. Giving `fdt`
back a heap list reintroduces an allocation before the allocator exists — the kernel
panics with "MemoryManager not bootstrapped" during handoff. Forming a PLIC pointer
from anything but the board base, or skipping a bounds check, reads or writes memory
that is not the PLIC.

## Evidence
The PLIC layout (priority `0x0+4*source`, enable `0x2000 + context*0x80 + (source/32)*4`
with the source as a bit, threshold `0x200000`, claim/complete `+4`) was verified on
QEMU 10.2.1 with OpenSBI v1.8 during the plan's M0 spike: a claim at context 1
returned source 10 after an injected UART byte, and the hart-0 S-mode enable for
source 10 is bit 10 of the word at `0x0c002080`. M6 initially implemented the enable
region source-major with base `0x2080`; QEMU computed that write as an out-of-range
word and dropped it, so no external interrupt ever fired until the layout was
corrected to the context-major pages QEMU's `sifive_plic.c` and `virt.h`
(`VIRT_PLIC_ENABLE_STRIDE 0x80`) define. The host unit tests build the `Plic` over a
heap register image; the `ecall`/CSR blocks are compiled only for `riscv64` targets.
M4's boot verified the console EID by contrast: EID `0x10` trapped to OpenSBI and
printed nothing (QEMU `-d int` showed the ecall looping), EID `1` printed every
character, and the allocation-free `fdt` parse was pinned by the "MemoryManager not
bootstrapped" panic it replaced.

## Status
verified
