# x86_64-mmu fault stacks

## Why this is hard
A fault on a corrupt task or kernel stack cannot reliably push its own interrupt
frame. The twin therefore needs a TSS with separate IST stacks for ordinary
faults and double faults. The GDT must be writable because the CPU updates
descriptor accessed and TSS busy state.

## Invariants relied on
The first five GDT selectors remain `0x08`, `0x10`, `0x18` and `0x20`, so STAR
and the existing entry code keep their layout. IST 0 belongs to the ordinary
fault handlers and IST 1 only to double fault. Initialization runs with IF=0,
and each stack is 16 KiB and 16-byte aligned. This does not add per-task kernel
stacks or user mode.

## What breaks if changed
Putting the GDT in read-only storage can fault when the CPU sets accessed bits.
A wrong TSS base, limit or selector causes `#GP` or a double fault. Sharing an
IST stack between nested faults can lose the first frame or recurse until the
machine resets. Calling the user print path from a fault can recursively fault;
fault reports must use kernel output. Double fault always takes the kernel
report path because its saved frame cannot reliably classify the original fault.

## Evidence
M1 installs the handlers before bootstrap and tests `faultprb high` in a fresh
x86_64-mmu VM. M4 changes the app-classified cases to require the ending-program
report, the shell's `faultprb faulted` line and a later prompt; kernel-classified
faults still require the halting report and no later prompt. The focused M1 QEMU
run passed all three probe cases; M2's `null` and `text` cases now require their
page-fault reports, and M4's `thread` and `syscall` cases pin group teardown and
kernel-halt behavior respectively.

## Status
verified in QEMU; unverified on hardware
