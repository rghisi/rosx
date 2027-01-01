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
`tests-integration/tests/fault_probe.rs` runs `faultprb null` and `faultprb text` on the
unprotected twin and requires a returned write plus a clean shell prompt. M1 adds
`faultprb high` in a separate fresh VM and requires the fault report and halt. The M0
gate is `ROSX_ARCH=x86_64-mmu cargo xtask test`; the M1 gate is the same twin suite.

## Status
verified
