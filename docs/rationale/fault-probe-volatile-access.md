# Fault probe volatile accesses

## Why this is hard
The probe deliberately accesses addresses outside its own allocations. Volatile accesses
make the intended read and write happen instead of letting the compiler optimize them away.
The text case reads the original byte and writes it back, so testing write permission does
not corrupt kernel code.

## Invariants relied on
M0 runs on the unprotected x86_64-mmu twin, where the identity mapping and CR0.WP state
allow both accesses to return. Later milestones make the null page unmapped and kernel text
read-only; the same accesses must then fault. The probe is test scaffolding and creates no
kernel resource or ownership grant.

## What breaks if changed
A plain load or store could be optimized away or reordered. Writing a different value to
kernel text would corrupt the kernel instead of only testing its permissions. Moving the
probe into a production path would expose an intentional invalid access outside the test.

## Evidence
`tests-integration/tests/fault_probe.rs` characterizes `faultprb null` and
`faultprb text` on the unprotected M0 twin with returned writes and clean shell
prompts. M1 adds `faultprb high` in a separate fresh VM and requires the fault
report and halt. M2 changes the expected behavior: `null` reports vector 14,
error `0x2`, address `0x0`; `text` reports vector 14, error `0x3`, at kernel
text; `high` retains error `0x2` at 4 GiB. M2 also adds `faultprb rodata`, whose
address is the measured `rodata_start` symbol `0xFFFF_8000_0014_2000`; it requires
error `0x3` at that real `.rodata` page. Each case requires the app-fault halting
line, no returned write or later prompt, and a still-running VM. The M0, M1 and
M2 gates are `ROSX_ARCH=x86_64-mmu cargo xtask test`.

## Status
verified
