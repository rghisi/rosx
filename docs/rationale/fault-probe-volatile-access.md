# Fault probe volatile accesses

## Why this is hard
The probe deliberately accesses addresses outside its own allocations. Volatile accesses
make the intended read and write happen instead of letting the compiler optimize them away.
The text and rodata cases read the original bytes and write them back, so testing write
permission does not corrupt kernel code. The syscall case restores its original four bytes
whenever the syscall returns on a flat port.

## Invariants relied on
M0 runs on the unprotected x86_64-mmu twin, where the identity mapping and CR0.WP state
allow both accesses to return. Later milestones make the null page unmapped and kernel text
read-only; the same accesses must then fault. The probe is test scaffolding and creates no
kernel resource or ownership grant.

## What breaks if changed
A plain load or store could be optimized away or reordered. Writing a different value to
kernel text without restoring it would corrupt the kernel instead of only testing its
permissions. Moving the probe into a production path would expose an intentional invalid
access outside the test.

## Evidence
`tests-integration/tests/fault_probe.rs` characterizes `faultprb null` and
`faultprb text` on the unprotected M0 twin with returned writes and clean shell
prompts. M1 adds `faultprb high` in a separate fresh VM and requires the fault
report and halt. M2 changes the expected behavior: `null` reports vector 14,
error `0x2`, address `0x0`; `text` reports vector 14, error `0x3`, at kernel
text; `high` retains error `0x2` at 4 GiB. M2 also adds `faultprb rodata`; the
integration harness now reads `rodata_start` from the kernel ELF and passes that
address to the probe, so layout shifts cannot silently turn it into a `.text`
probe. The `overflow` case recursively touches a 1 KiB volatile frame through an opaque
function pointer and prints the recursive function's runtime address. It requires
a vector-14 write fault whose page equals the fault-time guard diagnostic and
whose RIP is in that function. M4 adds `thread`, which faults in a spawned worker on its first dispatch while the
main thread waits, and `syscall`, which uses a completed worker handle with kernel
text as a WaitFuture output pointer. On the twin that write faults and halts the
kernel; on flat x86 ports the probe reads and restores the original four bytes
after `WaitFuture` returns, then reads them back before printing the success line.
The `overflow-after-thread` case waits for a clean worker before recursing, covering
fault-time guard classification after stack release. App-classified cases require the ending-program
line, `faultprb faulted`, a later shell prompt and a still-running VM; the syscall
case requires a kernel-classified halt and no later prompt on the twin. The optimized x86_64
ELF disassembly shows a `0x408`-byte frame and an indirect recursive call, rather
than a single-frame loop. The current `review2-twin-probes-4`,
`review2-flat64-probe-2`, and `review2-flat32-probe-2` runs each passed all nine
test functions on clean head `dab49d0e`, including post-thread overflow and the
flat read-back/restoration case. Earlier M3/M4 runs and gates remain historical
in the implementation log.

## Status
verified in QEMU; unverified on hardware
