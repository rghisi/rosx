---
status: decided
date: 2026-12-20
revisit-when: user space runs outside a single flat address space or gets its own page tables (the same trigger as `mmio-grant-returns-the-physical-address.md`), or a platform needs a third device address space
supersedes: mmio-grant-returns-the-physical-address.md
---

# Device windows are granted through one syscall pair, and the platform pool names the space

## Question

How does a driver claim device registers when one family reaches them through a separate port address space (x86) and every other family through memory (RISC-V today; ARM and m68k later), and how does the grant answer without colliding with `ERROR_BIT`?

## Chosen

One grant pair, `IoAcquire(base, len, out_ptr)` and `IoRelease(base, len)`, replaces `PortAcquire`/`PortRelease` (38/39) and `MmioAcquire`/`MmioRelease` (46/47). The requests carry no space: three argument registers hold `base`, `len` and the out-pointer.

- **The pool names the space.** `Platform::PORT_POOL` and `Platform::MMIO_POOL` merge into `Platform::IO_POOL: &'static [IoRange]`, where `IoRange { space: IoSpace, base: usize, len: usize }` and `IoSpace` is `Port` or `Memory`. The kernel admits the first pool entry that contains the request; that entry gives the space. A request that lies in no entry — or straddles the gap between two — is refused. First-match, not unique-match, and the real x86 pool needs it: `0x3F6` sits inside `0x280–0x3FF`, and the old authority's admission was any-containing-entry; under the cross-space invariant below every containing entry shares one space, so the answer is space-unique.
- **Pools are disjoint across spaces.** No `Port` entry may overlap a `Memory` entry numerically. On x86 this holds by construction: ports sit in `0..=0xFFFF`, device memory above 1 MiB, and the low 64 KiB of memory is never device MMIO. The pins run where the pool const lives: `arch/x86/x86-generic/src/pool.rs` host-tests the space names, the exact contents, and that every known caller span is covered; riscv64's one-entry pool makes the invariant vacuous and its bin crate runs no host tests, so its behaviour is pinned through the integration probe.
- **The answer is an out-struct, not the return value.** On success the kernel writes `{ base, space }` through `out_ptr` and returns 0. The grant no longer overloads the base as the success token, so the `ERROR_BIT` (`1 << 31`) ceiling on the base and the `MmioAuthority` guard that enforced it go away. Device memory above 2 GiB (the x86 APIC at `0xFEE0_0000`, PCIe BARs, 64-bit RISC-V windows) becomes grantable. When user tasks get their own tables, the same call maps the window and writes the mapped address into `base`; the wire survives.
- **One grant authority.** `PortAuthority` and `MmioAuthority` collapse into one table over `IoRange`: exclusive across tasks (`IoRangeBusy`), pool-bounded (`IoRangeNotInPool`), idempotent for the holder, bounded (`IoGrantTableFull`), revoked on `Exit` and `Kill` through one `ForRevokingIoGrants` driven port. The `Port*` and `Mmio*` error codes merge into `Io*` codes in the same `0x05xx` band.
- **Access stays per space.** `Port` windows keep the mediated `PortIn`/`PortOut`/block syscalls, where the kernel executes the `in`/`out` through the `PortIo` HAL trait and authorizes each access against the grant. `Memory` windows are dereferenced by the owner with volatile accesses. `usrlib::io::IoWindow` replaces `MmioWindow` and dispatches on the space (a volatile load or store, or the port syscall) behind one `read8/16/32`, `write8/16/32` surface; typed constructors (`IoWindow::acquire_port`, `IoWindow::acquire_memory`) refuse a grant of the other space, so a wrong base cannot silently change the access mode. Drivers whose registers do not depend on the bus (the 16550 UART on COM1 and on `virt`'s UART0) are written once over `IoWindow`.
- **The platform declares only what it has.** An arch with no port space lists no `Port` entries. `Platform::PortIo` stays (the kernel executes port accesses), but non-x86 arches share one `NoPortIo` in `kernel/src/platform/` instead of a panicking stub each; it is unreachable because no `Port` grant can exist.

The maintainer approved this direction on 2026-12-20. The `system` changes (syscall numbers, `IoSpace` wire values, `Io*` error codes, the out-struct layout) are fixed in the implementing plan and confirmed there before the first commit that touches `system`. The io numbers were confirmed at 48/49 on 2026-12-20 and renumbered to **`IoAcquire = 50`, `IoRelease = 51`** on 2026-12-22, when #238 merged `IpcListClasses = 48`/`IpcListServices = 49` into `main` first; the maintainer yielded the lower pair rather than rewrite a merged wire. The `IoSpace` values, the `IoGrant` out-struct and the five `0x05xx` `Io*` error codes are unchanged by the renumber.

## Alternatives

- **Keep two syscall pairs and fix `ERROR_BIT` only (out-pointer on `MmioAcquire`).** The smaller ABI change; leaves two near-identical authorities, two error sets and two user-side window types. Superseded by this record; remains the fallback if the unified change stalls, since the out-struct is shared.
- **A `space` argument on the call.** Needs a fourth register with the out-pointer; a request struct in user memory fixes that at the price of more ABI than the pool-driven form.
- **Return 0 on success with no out channel.** Cheapest, but forces a second ABI change the day the grant must report a mapped address.
- **Mediate MMIO per access (`MmioRead`/`MmioWrite`).** A trap per register hurts queue-style devices; rejected in `mmio-grant-returns-the-physical-address.md`.
- **Direct port access through the x86 per-task I/O permission bitmap.** Leaks x86 state into the context switch for no gain while the address space is flat; deferred until user tasks get their own address spaces.

## Consequences

- Port I/O stays an x86 concept; ARM and m68k platforms declare `Memory` entries only. The three x86 port drivers (`atad`, `ne2kd`, `pcid`) migrate to `IoAcquire`.
- Direct memory access to device registers carries the cooperative-grant limit of `docs/rationale/mmio-window-volatile-access.md`; the unified grant does not change it.
- Barriers and device-memory attributes (RISC-V `fence`, ARM `dsb` and page attributes) belong to the arch layer when real hardware arrives; `IoWindow`'s memory path does not carry them today.
- Work lands in this order, each step green on `cargo xtask check` on its own: the generic grant table over `IoRange` with `NoPortIo` (no ABI change); the unified syscall pair, `IoWindow` and the driver migrations (the `system` change); the shared 16550 driver. The implementing plan updates `docs/architecture/syscall-edge.md`, `disk-and-blockd.md` and `riscv64-virt.md`, and records every new `unsafe` token per `record-unsafe-or-baseline-raise`.
