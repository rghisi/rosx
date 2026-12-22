# Unified I/O windows — one grant pair whose pool names the space

> **Status:** planned (2026-12-20). Written against `main@ca6f913` (PR #232, the riscv64 port, is merged). Nothing in this plan is built yet.
> **Origin:** the maintainer asked (2026-12-20) whether `PortIo` and the new MMIO grant can be unified and which one each future port uses. The discussion ended in `docs/decisions/io-windows-are-granted-through-one-syscall-pair.md`, which this plan implements.
> **Evidence base:** a read of `kernel/src/{port_authority,mmio_authority}.rs`, `kernel/src/syscall/{port,mmio,hosts}.rs`, `kernel/src/platform/{platform,portio,mmio}.rs`, `kernel/src/lifecycle/mod.rs`, `kernel/src/kernel.rs`, `system/src/{syscall_numbers,error}.rs`, `usrlib/src/{mmio,syscall,error}.rs`, `arch/x86/x86-generic/src/port.rs`, `arch/riscv/riscv64/src/{cpu,main}.rs`, `apps/{atad,ne2kd,pcid,uartd,mmio}`, `tests-integration/tests/mmio_probe.rs`, `docs/architecture/{syscall-edge,disk-and-blockd,riscv64-virt}.md`, `docs/rationale/mmio-window-volatile-access.md`. Nothing here was built or run by the author.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first, and load the `design-review` skill before M1 and again before each commit.

## Goal

A. One grant table over `IoRange { space, base, len }` replaces `PortAuthority` and `MmioAuthority`; `Platform::PORT_POOL` and `Platform::MMIO_POOL` merge into `Platform::IO_POOL`, and the pool entry names the space (`Port` or `Memory`).
B. One syscall pair, `IoAcquire(base, len, out_ptr)` and `IoRelease(base, len)`, replaces `PortAcquire`/`PortRelease` (38/39) and `MmioAcquire`/`MmioRelease` (46/47). The grant answers `{ base, space }` through the out-pointer and returns 0, so the `ERROR_BIT` ceiling on the base disappears.
C. `usrlib::io::IoWindow` replaces `MmioWindow` and the drivers' private port wrappers: one `read8/16/32`, `write8/16/32` surface that dispatches on the space. Non-x86 arches share one `NoPortIo`.

What does not change: `PortIn`/`PortOut`/`PortInBlock`/`PortOutBlock` and the `PortIo` HAL trait (the mediated access path), `IrqSubscribe`/`IrqClear`, the IPC and future wires, `protocol/*`, the 486 floor, the boot plans. New `unsafe`: none expected (`IoWindow` keeps `MmioWindow`'s two volatile blocks). Approvals: the direction was approved on 2026-12-20; the M3 numbers, `IoSpace` values and out-struct were approved on 2026-12-20, and only the five `Io*` error code values are confirmed with the maintainer at M3.

## Today

- Two mirrored authorities: `kernel/src/port_authority.rs` (595 lines, `u16` inclusive ranges, `Platform::PORT_POOL`) and `kernel/src/mmio_authority.rs` (365 lines, `usize` base and length, `Platform::MMIO_POOL`). Both grant exclusively across tasks, idempotently for the holder, with an eight-entry table, and are revoked on `Exit` and `Kill` through `ForRevokingPortGrants` and `ForRevokingMmioGrants` (`kernel/src/lifecycle/mod.rs`).
- Syscalls: `PortAcquire` 38, `PortRelease` 39 (`system/src/syscall_numbers.rs`), `MmioAcquire` 46, `MmioRelease` 47 (the riscv plan's 45/46 is stale; `FutureCancel` is 45). Port error codes `0x0501–0x0505`, MMIO codes `0x0506–0x050A` (`system/src/error.rs`).
- `MmioAcquire` answers the base as its success token, so `MmioAuthority::acquire` refuses any range whose end reaches `ERROR_BIT`. **Unverified:** the same cap is not applied to port grants. Settle at M0 with a unit test on `PortAuthority`.
- x86 pools: `X86_PORT_POOL` (`arch/x86/x86-generic/src/port.rs`) is `0x1F0–0x1F7`, `0x3F6`, `0x280–0x3FF`, `0xCF8–0xCFF`, `0xC000–0xFFFF`; both x86 `MMIO_POOL`s are empty; riscv64 `PORT_POOL` is empty and `MMIO_POOL` holds UART0 (`0x1000_0000`, len `0x100`). `RiscvPortIo` is four panicking stubs (`arch/riscv/riscv64/src/cpu.rs`).
- User space: `atad`, `ne2kd` and `pcid` call `Syscall::port_acquire` and keep private `port_in`/`port_out` wrappers; `uartd` and the `mmio` probe use `MmioWindow`. `usrlib/src/error.rs` has `PortError` and `MmioError`.
- `tests-integration/tests/mmio_probe.rs` pins the refusal text per arch (`MMIO range not in the platform pool` on x86, `MMIO range already acquired` on riscv64).
- **Unverified:** every other caller of the four old syscall numbers or of `PortError`/`MmioError`. Settle at M0 with `grep -rn "port_acquire\|port_release\|mmio_acquire\|mmio_release\|PortError\|MmioError" --include=*.rs .`.
- **Unverified:** the x86 pool disjointness claim (no device memory in `0..0x10000`). Settle at M0 by reading every pool entry; the M4 unit test then pins it.

## Design

**Types (kernel, `platform/io.rs`, replacing `portio.rs`'s range types and `mmio.rs`).** `IoSpace { Port, Memory }`; `IoRange { space, base: usize, len: usize }` with `contains(space-agnostic base, len)` and `overlaps`. `PortWidth` and the `PortIo` trait stay in `portio.rs` (HAL for the mediated path). Principle: domain knowledge is owned by the allocating subsystem — the pool entry, declared by the arch, owns the space.

**Authority (`kernel/src/io_authority.rs`).** `IoAuthority::new(pool)`; `acquire(task, base, len) -> Result<IoGrant, ErrorCode>` finds the single pool entry that contains the request (none or a straddle is `IoRangeNotInPool`), then applies the shared rules: idempotent for the holder, `IoRangeBusy` against another task's overlap, `IoGrantTableFull` at eight entries. `authorize_single` and `authorize_block` stay as the per-access check for the mediated port syscalls and refuse a range whose grant is not in the `Port` space. One `ForRevokingIoGrants` driven port replaces the two revoke ports.

**Pool invariant.** No `Port` entry overlaps a `Memory` entry numerically. A unit test over every arch's `IO_POOL` (x86_64, x86_32, riscv64) pins it; the test lives with the pool consts it checks.

**Wire (`system`, numbers and layout approved 2026-12-20; io numbers renumbered 2026-12-22).** `IoAcquire = 50`, `IoRelease = 51` — originally confirmed at 48/49, but #238 merged `IpcListClasses = 48`/`IpcListServices = 49` into `main` first, so the maintainer yielded the lower pair and the io pair took the next free numbers (recorded in `plans/unified-io-windows-impl.md`); 38/39/46/47 are retired (`TryFrom` answers `Err`). `IoSpace` crosses the wire as `Port = 0`, `Memory = 1`. The out-struct is `#[repr(C)] IoGrant { base: usize, space: usize }`. `ErrorCode` gains `IoAccessDenied`, `IoRequestInvalid`, `IoRangeNotInPool`, `IoRangeBusy`, `IoGrantTableFull`, taking the places of the ten `Port*`/`Mmio*` codes in the `0x05xx` band; the exact values are chosen at M3. The kernel writes the out-struct through a new `UserMemory` method, so the adapter stays the only dereference site (`docs/architecture/syscall-edge.md`).

**User space.** `usrlib::io::IoWindow { base, len, space }` with `acquire_port(base, len)` and `acquire_memory(base, len)` that refuse a grant of the other space with `IoError::WrongSpace`, and `read8/16/32`, `write8/16/32`, bounds- and alignment-checked as `MmioWindow` is today. The `Memory` path is `MmioWindow`'s volatile access; the `Port` path calls `Syscall::port_in`/`port_out` at `base + offset`. `Drop` releases the grant. `IoError` replaces `PortError` and `MmioError`. The block variants stay on `Syscall::port_in_words`/`port_out_words`.

**Platform.** `Platform::IO_POOL: &'static [IoRange]`; `Platform::PortIo` stays. `kernel/src/platform/portio.rs` gains `NoPortIo` (every method unreachable by the pool invariant — no `Port` grant can exist on an arch that lists none), used by riscv64.

## Milestones

### M0 — pin the behaviour
Characterisation tests that pass on the unchanged code, and the answers to every **Unverified:** claim above.
- `kernel/src/port_authority.rs`: a test that a port grant has no `ERROR_BIT` cap (settles the first claim).
- The two greps of `Today`, their output recorded in the impl file.
- Read each x86 and riscv pool entry; record the disjointness result.
- Load `design-review`; record the docs and checklist sections that apply.
Gate: `cargo xtask check`; `cargo test -p kernel -- --test-threads=1`.

### M1 — one grant table, two instances (no ABI change)
Extract the shared table into `kernel/src/grant_table.rs`: generic over a small `GrantRange` trait (`overlaps`, `contains`) with the error codes as associated consts. `PortAuthority` and `MmioAuthority` become thin instances; their public methods and every existing unit test stay unchanged.
Gate: `cargo xtask check`; `cargo test -p kernel -- --test-threads=1` with the M0 and old tests unchanged and green.

### M2 — `NoPortIo`
Add `NoPortIo` to `kernel/src/platform/portio.rs` with a unit test pinning that riscv64's pool lists no `Port` entry, which is what makes it unreachable. riscv64 drops `RiscvPortIo` and names `NoPortIo`. The `Platform::PortIo` bound stays.
Gate: `cargo xtask check`; `cargo xtask build riscv64` boots to the shell (integration `riscv64` smoke through `cargo xtask test`).

### M3 — the wire (`system`; numbers and layout approved, confirm the error code values)
`system`: `IoAcquire`/`IoRelease` numbers, the `IoGrant` layout, `IoSpace` wire values and the five `Io*` error codes with round-trip tests; the old numbers and codes leave the enum. Ask the maintainer to confirm the five error code values before the commit.
Gate: `cargo test -p system`. Removing the old numbers breaks the kernel and user space until M4 and M5 land, and every commit must pass `cargo xtask check`, so M3, M4 and M5 are one commit; the impl file keeps them as three milestones.

### M4 — kernel: the unified authority and syscall domain
`platform/io.rs` types; `Platform::IO_POOL` replaces both pool consts; `io_authority.rs` replaces the two authorities and the two grant-table instances; `syscall/io.rs` (pure `decode`, `handle`, `IoHost`) replaces the acquire and release arms of `syscall/port.rs` and the whole of `syscall/mmio.rs`; `hosts.rs` gains `KernelIoHost`; `lifecycle` takes `ForRevokingIoGrants`; `UserMemory` gains the out-struct write with a fake for the unit tests. Unit tests cover grant, busy, not-in-pool, straddle, table-full, idempotent, wrong-space authorization (a `Memory` grant does not authorize `PortIn`), revoke on `Exit` and `Kill`, and the pool disjointness of each arch's pool.
Gate: `cargo xtask check`; `cargo test -p kernel -- --test-threads=1`.

### M5 — user space and the arch pools
`usrlib`: `io.rs` (`IoWindow`, `IoError`), `Syscall::io_acquire`/`io_release`, the old `mmio.rs` and `PortError`/`MmioError` deleted. `atad`, `ne2kd`, `pcid` use `IoWindow::acquire_port` and drop their private wrappers; `uartd` and the `mmio` probe use `acquire_memory`. The arch crates declare `IO_POOL` (x86 ports from `X86_PORT_POOL` as `Port` entries, riscv64 UART0 as a `Memory` entry); `xtask/arch-rules.txt` is updated for any renamed crate edge. `mmio_probe.rs` follows the new refusal texts (`I/O range not in the platform pool`, `I/O range already acquired`) and gains an x86 case that an `ata`-range acquire through the probe succeeds.
Gate: `cargo xtask check`; `cargo xtask test` on both x86 arches and riscv64 (through `xtask-verify`).

### M6 — docs
Update `docs/architecture/syscall-edge.md` (the `io` domain, numbers, the out-struct), `docs/architecture/disk-and-blockd.md` (`IoAcquire` replaces `PortAcquire`, `IO_POOL`), `docs/architecture/riscv64-virt.md` (the MMIO invariant and the `ERROR_BIT` clause), `docs/rationale/mmio-window-volatile-access.md` (`IoWindow`), `docs/decisions/rom-map-assumes-flat-address-space.md` (its pointer to the superseded record) and `AGENTS.md`'s invariant index line for ports. Record the `unsafe` counts: expected unchanged; if they move, load `record-unsafe-or-baseline-raise`.
Gate: `cargo xtask check`.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill, on the final head.

## Out of scope

- A shared 16550 driver over `IoWindow` serving COM1 on x86 and UART0 on riscv: `docs/todo/shared-16550-driver.md`.
- Memory barriers and device-memory page attributes for real RISC-V and ARM hardware; they land with the first real board.
- Per-task I/O permission bitmaps and MMU mapping of windows; both wait for user tasks with their own address spaces (the record's `revisit-when`).
- x86 `Memory` pool entries (APIC, PCIe BARs): added with the first driver that needs one.
