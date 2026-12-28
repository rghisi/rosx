# The RISC-V machine seams

## Why this is hard
Three seams in `arch/riscv/riscv-generic` cross from Rust into the machine with no safe
Rust equivalent: the SBI `ecall` (firmware calls use the RISC-V call ABI, not Rust's),
the supervisor CSR accessors (a CSR address is an instruction immediate, so no function
can take one at runtime), and the PLIC register frame (device registers are MMIO at a
board-fixed physical address). Each needs `unsafe` at exactly one point.

The kernel-side seams live once in `arch/riscv/riscv-generic-kernel` (both widths link
the same crate; the port keeps only its assembly): the trap frame is a raw pointer the
`trap.S` hands over (`mv a0, sp`), the trapped instruction at `sepc` must be read to
size the `ebreak` advance, `trap_dispatch` and `kernel_main` are `#[unsafe(no_mangle)]`
because `trap.S` and `boot.S` `call` them by name, `swap_context` is an `extern "C"`
declaration of the port's assembly, and `wfi` halts the hart.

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
- The trap frame pointer comes from `trap.S` and is valid only inside `trap_dispatch`,
  which the assembly calls with the interrupted hart's registers on the kernel stack
  (then restores them from the frame and runs `sret`); the `sepc` instruction read is an
  unaligned `u32` read of user memory the kernel may not trust, used only to choose the
  `ebreak` advance (4 or 2 bytes).
- The `no_mangle` names are the ABI between the port's assembly and the shared crate:
  `trap_dispatch` (called by `trap.S` with the frame pointer in `a0`) and `kernel_main`
  (branched to by `boot.S` with `a0` = hartid, `a1` = the FDT pointer). Renaming either
  side silently branches into nothing.
- `swap_context` is declared `extern "C"`: the port's
  `context_switching.S` owns the definition, and the frame layout (`FRAME_BYTES` =
  `15 * size_of::<usize>()`) must match that assembly's slot order on both widths.
  The `asm!` before the call is a commented no-op that ties the state register into a
  register; its `nomem` option says the statement touches no memory, so it is not a
  fence: the `asm!` statement itself orders nothing.

## What breaks if changed
Dropping the argument registers or reordering them in `ecall` silently calls the wrong
firmware function. Moving the console wrapper to an extension ID the firmware does not
serve is silent too: the ecall returns, the character vanishes, and boot looks dead.
Hand-writing a CSR accessor with a runtime address does not assemble; deleting the
macro's `concat!`/`stringify!` trick breaks the immediate requirement. Giving `fdt`
back a heap list reintroduces an allocation before the allocator exists — the kernel
panics with "MemoryManager not bootstrapped" during handoff. Forming a PLIC pointer
from anything but the board base, or skipping a bounds check, reads or writes memory
that is not the PLIC. Moving `trap_dispatch` or `kernel_main` off their `no_mangle`
names, or moving `swap_context` without moving the port's `context_switching.S`, breaks
the boot chain at the first trap or the first context switch.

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

The shared-kernel extraction proved the `no_mangle` library seam: `nm` on the linked
riscv64 binary shows `trap_dispatch` as a global text symbol provided by
`riscv-generic-kernel` and referenced from the port's `trap.S`, while `swap_context`
and `trap_vector` come from the port's `global_asm!`; both widths' integration suites
end every plan step of `plans/riscv-generic-kernel-impl.md` at 190/0/6 per arch —
the three failed first runs the log names (M0 `kstats_mem`, M3
`waitset_timer_order`, M4 `mmio_probe`) are the input-stall family of
`docs/todo/riscv-input-stall-flake.md`, not slow boots — and the suites exercise
every trap class the shared dispatch handles: ebreak syscalls, the timer arm and
PLIC external interrupts.

## Status
verified
