# IoWindow's volatile accesses

## Why this is hard
`IoAcquire` answers a window's physical base and space through its out-struct while every
task shares one flat address space (`docs/decisions/io-windows-are-granted-through-one-syscall-pair.md`),
so the owner of a `Memory` window must dereference a raw address to touch a device register.
Ordinary loads and stores would let the compiler merge, reorder or drop them; device
registers are not memory. Only `read_volatile`/`write_volatile` express "this access must
happen". The same window over a `Port` space never forms a pointer at all: every access
travels the mediated `PortIn`/`PortOut` syscalls, where the kernel executes the `in`/`out`
against the grant.

## Invariants relied on
The kernel's `IoAuthority` validated the range against `Platform::IO_POOL` once at acquire
time and revoked every grant on `Exit` and `Kill`. `IoWindow` bounds-checks every offset
(and its alignment) against the acquired length before forming the pointer — and, on a
`Port` window, before handing the address to the syscall — so the pointer is only ever
formed from that checked address.

The grant is a **cooperative allocation record, not a protection boundary**: every task
runs in one flat address space with no MMU, so any task can dereference a device address
without ever calling `IoAcquire`, and revocation only removes the table entry — it stops
nothing. The window bounds stop `IoWindow` from naming a register the task did not acquire;
they cannot stop a task that ignores `IoWindow`. The same limitation the port grant
carries on x86 (`docs/decisions/rom-map-assumes-flat-address-space.md`).

## What breaks if changed
Removing a bounds check lets a user offset reach a register the task never acquired.
Replacing a volatile access with a plain one lets the compiler optimize away or merge
device transactions. Dropping the release in `Drop` leaks the grant until task exit.
Stating the grant as protection would be a false claim: it coordinates owners of a
scarce device, it does not fence anyone.

## Evidence
`usrlib/src/io.rs` unit tests cover bounds rejection, alignment and the port-space address
bound; the integration `mmio` probe pins the pool refusals and a successful acquire on
every arch (`tests-integration/tests/mmio_probe.rs`).

## Status
verified
