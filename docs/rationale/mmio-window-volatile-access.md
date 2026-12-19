# MmioWindow's volatile accesses

## Why this is hard
`MmioAcquire` answers the window's physical address while every task shares one flat
address space (`docs/decisions/mmio-grant-returns-the-physical-address.md`), so user
space must dereference a raw address to touch a device register. Ordinary loads and
stores would let the compiler merge, reorder or drop them; device registers are not
memory. Only `read_volatile`/`write_volatile` express "this access must happen".

## Invariants relied on
The kernel's `MmioAuthority` validated the range against `Platform::MMIO_POOL` once at
acquire time and revoked every grant on `Exit` and `Kill`, so the address stays inside
a granted window for the wrapper's whole life. `MmioWindow` bounds-checks every offset
against the acquired length before forming the pointer, and the pointer is only ever
formed from that checked address.

## What breaks if changed
Removing a bounds check lets a user offset reach a register the task never acquired.
Replacing a volatile access with a plain one lets the compiler optimize away or merge
device transactions. Dropping the release in `Drop` leaks the grant until task exit.

## Evidence
`usrlib/src/mmio.rs` unit tests cover bounds rejection; PR #232's M2 integration case
proves an empty pool answers `MmioRangeNotInPool` on x86_64.

## Status
verified
