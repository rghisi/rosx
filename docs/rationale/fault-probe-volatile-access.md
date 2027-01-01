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
address was the M2 `rodata_start` symbol `0xFFFF_8000_0014_2000`; it required
error `0x3` at that real `.rodata` page. M3 moves the measured symbol to
`0xFFFF_8000_0014_3000` and re-pins the probe and test to that address. M4's merged
layout moves `rodata_start` to `0xFFFF_8000_0015_0000`, and the probe and test are
re-pinned to that real section. The `overflow` case recursively touches a 1 KiB volatile frame through an opaque
function pointer and prints the recursive function's runtime address. It requires
a vector-14 write fault whose page equals the kernel-logged guard and whose RIP
is in that function. M4 adds `thread`, which faults in a spawned worker on its first dispatch while the
main thread waits, and `syscall`, which uses a completed worker handle with kernel
text as a WaitFuture output pointer. App-classified cases require the ending-program
line, `faultprb faulted`, a later shell prompt and a still-running VM; the syscall
case requires a kernel-classified halt and no later prompt. The optimized x86_64
ELF disassembly shows a `0x408`-byte frame and an indirect recursive call, rather
than a single-frame loop. The M0–M4 gates are `ROSX_ARCH=x86_64-mmu cargo xtask test`;
M3's `m3-fault-probe-kernel-guard` and `m3-twin-test-review2` runs passed the five
then-existing cases, and M4's focused runs are recorded in the implementation log.

## Status
verified in QEMU; unverified on hardware
