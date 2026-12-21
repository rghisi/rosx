---
priority: low
date: 2026-12-20
trigger: `plans/unified-io-windows.md` has landed, or an x86 serial console input driver is wanted
---

# A 16550 driver shared by x86 and riscv64

`uartd` keeps the 16550 register offsets (`RBR`, `IER`, `LSR`) and talks to them through `IoWindow` (a `Memory` window on riscv64). `IoWindow` exists, so the register logic can be written once over it: COM1 on x86 is a `Port` window at `0x3F8` (inside `X86_PORT_POOL`), UART0 on riscv64 is a `Memory` window at `0x1000_0000`. Move the device logic out of `apps/uartd` into a crate both daemons share; the transport (IRQ source, `inputd` push) stays per platform.
