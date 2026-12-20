---
priority: normal
date: 2026-12-20
trigger: the riscv64 integration suite times out waiting for input-driven output again
---

# The riscv64 integration console stalls on input once in ~30 runs

While chasing the CRLF race in `ipc_vfs` (fixed in the harness by
normalizing the firmware console's CRLF at the `UartStdio` boundary),
one of 30 local runs failed differently: the guest booted, the shell
prompt appeared, the harness sent `vfs\n`, the transcript ended at
`rose> vf` — the shell echoed `v` and `f`, then nothing for 180 s. The
test's wait timed out. The same shape would stall any input-driven
test on this port.

One observation, unattributed. The guest paths that look sound: the
UART IRQ is level-triggered and masked until `uartd` clears it, and
IRQ events go to a queued mailbox (`deliver_to_service` ->
`mailbox_manager.push_back`), so a byte arriving during `uartd`'s
event-consume gap re-fires the line after the unmask instead of being
lost. What is not ruled out: a QEMU `-chardev stdio` stdin drop, the
harness output reader dying (`Err(_) => break`), or a guest output
path stalling after the echo (the shell may have run `vfs` and its
output was lost).

Work: when it recurs, capture which side stalled — have the guest
answer a second, independent channel (a kernel-side counter over the
console or kstatsd), or run QEMU with `-d int`/chardev tracing — and
attribute before fixing. It has never been seen in CI; the riscv
integration job has run this suite many times without it.
