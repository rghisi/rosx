---
priority: normal
date: 2026-12-19
trigger: the first riscv64 QemuSession — planned as M6 of plans/riscv64-virt-port.md (PR #232, unmerged at the time of writing); that change deletes this file
---

# The UART test console is deferred to its first caller

`tests-integration/src/console/` has two seams (`OutputChannel`, `KeyInjector`) and one
production pair (`DebugconStdout`, `MonitorSendkey`). The UART implementation is specified but
not built, because no arch selects it and AGENTS.md forbids test-only production surface.

The specification lives in Design 3.5 of `plans/harness-console-channels.md`: a stdio chardev
owned by the runner (`-chardev stdio,id=rosxcon,signal=off -serial chardev:rosxcon`, never
`-nographic`), one stream for both directions, the ANSI encoding table, the guest-decoder
contract, `Delivery::Direct` (flow control measured on QEMU 8.2.2), and a `cat`-backed wiring
test that lands with the implementation.

Work when the trigger fires: implement the UART output channel and key injector in
`tests-integration/src/console/`, widen `Console::for_arch` and `InjectError` for the new
injector's wording, land the wiring test, and delete this file.
