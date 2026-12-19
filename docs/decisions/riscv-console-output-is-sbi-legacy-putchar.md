---
status: open
date: 2026-12-19
revisit-when: the reference QEMU ships an OpenSBI that implements the SBI Debug Console extension (SBI 2.0), or the legacy extension disappears from a target firmware
---

# Kernel output on riscv64 is the SBI legacy putchar

## Question

How does the riscv64 kernel write its console output?

## Chosen

SBI legacy `putchar` (`a7 = 1`). The runtime on QEMU 8.2.2 is SBI 1.0, so there is no Debug Console extension. The UART transmit register is OpenSBI's; `uartd` only reads.

M4 re-proved the choice on QEMU 10.2.1 / OpenSBI v1.8 and sharpened it: that firmware answers the *legacy DBCN* extension (EID `0x10`) with `SBI_ERR_NOT_SUPPORTED` and prints nothing — a kernel console on EID `0x10` runs its ecalls into silence — while the classic legacy EID `1` prints every character. Evidence: `docs/rationale/riscv-machine-seams.md` and `plans/riscv64-virt-port-impl.md` (M4).

## Alternatives

- Direct MMIO writes to the 16550 from the kernel: ties the kernel to the board layout and competes with the firmware for the transmit register.
- A transmit path in `uartd`: puts early boot and panic output behind a daemon.

## Consequences

Output works before any daemon exists and during panics. Moving to the Debug Console extension later changes one `KernelOutput` implementation.
