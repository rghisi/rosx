# PSX expansion board emulation — RAM, storage and Ethernet on PCSX-Redux

> **Status:** planned (2027-01-02). Written against `main@668c14a`. Nothing in this plan is built yet.
> **Origin:** the maintainer wants networking on psx and a custom expansion board; the board is designed in `docs/psx-expansion-board.md`.
> **Evidence base:** `docs/psx-expansion-board.md`, `docs/architecture/psx.md`, `arch/mips/psx/src/{main,lib}.rs`, `arch/mips/psx-runner/src/lib.rs`, `apps/blockd/src/provider.rs`, `apps/ipd/src/main.rs`, and the source of PCSX-Redux `b9df8e0d` (`src/core/psxmem.cc`, `psxhw.cc`).
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/psx.md` and the design note first.

## Goal

A. A Lua model of the board that the psx runner loads on request (`-dofile`).
B. RosX detects the board and uses its 8 MiB, its storage and its Ethernet.
C. Without the board, the port behaves as it does today.

No change to `protocol/*` wire formats or the syscall ABI, and no third-party crate. `system/src/boot_disk.rs` gains roster names. New `unsafe` is expected in `arch/mips/psx` and needs a baseline record.

## Today

- The kernel gives the allocator main RAM only (`boot_memory` in `arch/mips/psx/src/main.rs`); `MemoryBlocks` holds up to 32 blocks.
- `IO_POOL` has three windows; IRQ10 is already in `USER_IRQ_LINES`.
- The runner builds a fixed command (`psx_command`) with no `-dofile`.
- `blockd` reaches a device through `Provider`, by the names `ata` and `cd`.
- `ipd` talks to its NIC through `net_protocol::client::{Ne2k, NicLink}`; `Ne2k::connect` dials the class `ethernet`, so a second daemon serving that class needs no protocol change.
- The port has no network stack on its roster.

Measured on the pinned emulator with standalone programs, not with RosX:

- With no PIO cartridge, accesses inside the `/CS0` window reach `UnknownMemoryRead(address, size)` and `UnknownMemoryWrite(address, size, value)`. Data and instruction fetches both worked, up to 3 MiB into a 4 MiB window.
- A script moved 1300 bytes between guest code and a host TCP socket with `luv`.
- Writing bit 10 of `I_STAT` through `PCSX.getScratchPtr()` was visible to the guest. That the CPU takes the interrupt is **Unverified:** (M5).
- A DEV8 access needs `0x1F80101C` widened first, or it faults. A read breakpoint there can supply the value.

**Unverified:**

- The allocator and user-memory checks accept a second region at `0x9F000000` (M0: `cargo test -p kernel -- --test-threads=1` with a two-region case).
- A write breakpoint can recover the stored value (M3).
- How an integration test can ask the runner for the board (M1: read `tests-integration/src` and `arch/runner-core`).

## Design

- **One script, split by device:** `arch/mips/psx-board/` holds `board.lua` (hooks and dispatch) plus `ram.lua`, `registers.lua`, `storage.lua`, `net.lua`. It implements the register table of the design note; the note is the contract, and a change to either updates both.
- **Opt-in:** `ROSX_PSX_BOARD=1` adds `-dofile` to the session; storage also needs `-debugger`. Unset, the command vector is byte for byte today's.
- **Errors are loud:** PCSX-Redux deletes a hook that raises. Every hook body runs under `pcall` and logs the failure with the prefix `[BOARD]`.
- **Kernel:** `arch/mips/psx` widens DEV0 and DEV8, probes `ID`, and only then adds `0x9F000000..0x9F7FF000` as a second free block. The last 4 KiB stay out (design note, "Memory rules"). All of it stays in `arch/`; `kernel/` does not change.
- **Drivers are daemons:** `sdd` is a `blockd` provider (service `sd`, source `sd0`); `expnetd` serves the `ethernet` class. Both acquire a DEV8 window added to `IO_POOL`.
- **Host network:** `net.lua` sends each frame as one UDP datagram to a multicast group, the shape the x86 `ip_inject` test witnesses.
- **Register emulation:** `docs/decisions/psx-board-registers-are-emulated-with-breakpoints.md`.

## Milestones

### M0 — pin the behaviour
Add a kernel allocator test with two separate free regions. Record the psx suite on the unchanged head. Settle the M0 item above.
Gate: `cargo xtask check` green; the psx integration suite verdict, with its counts, in the evidence log.

### M1 — load a board script on request
Runner: `ROSX_PSX_BOARD`, `-dofile`, and a `board.lua` that only prints `[BOARD] loaded`. Unit tests pin both command vectors.
Gate: `cargo test -p psx-runner`; `cargo xtask check`; a board session prints the line and a plain session does not.

### M2 — 8 MiB of expansion RAM
`ram.lua` (a buffer behind the window, sizes 1, 2 and 4); kernel window setup, probe and second block. Without a board the probe finds nothing and adds nothing. Because `ID` lives in DEV8, this step includes the `ID` read breakpoint and `-debugger`.
Gate: an integration case where `mem` reports at least 15 MiB total with the board, and the existing total without it; `cargo xtask check`.

### M3 — the register file
`registers.lua` with `ID`, `VERSION`, `CAPS`, `IRQ_STATUS`, `IRQ_ENABLE` and `MAILBOX`, reads and writes. Settle the write-breakpoint claim; if it fails, stop and ask before patching the emulator. Update the decision record. Measure suite time with the debugger on and off.
Gate: an integration case that writes and reads back `MAILBOX`; `cargo xtask check`.

### M4 — storage
`storage.lua` backed by a host image; `sdd`; `blockd` source `sd0`; roster entries. Boot plan unchanged: the test starts the daemon by hand, as `start_ipd` does.
Gate: an integration case that mounts `sd0`, reads a file the host wrote and reads back a file the guest wrote; `cargo xtask check`.

### M5 — Ethernet
`net.lua`; `expnetd` with IRQ10 delivery; `ipd`, `tcpd`, `ip` and `tcp` on the disc. Prove that an IRQ10 raised by the script reaches the daemon.
Gate: integration cases for ARP who-has and ICMP echo from a host witness on the multicast group; `cargo xtask check`.

### V — merge evidence
Run the default `cargo xtask verify` and the psx suite, with and without the board, through the `xtask-verify` skill on the final head. Update `docs/architecture/psx.md`. Record what is left to CI.

## Out of scope

- The board itself, RP2350 firmware and the boot window (`BOOT`, loading RosX from the card).
- DMA: the emulator has no channel 5 transfer.
- Bus width, delays and `/WR1`: the emulator does not model them (`docs/todo/psx-expansion-board-hardware-checks.md`).
- Reaching the outside network (`passt` or similar).
- Fitting the port in the retail 2 MiB of main RAM (`docs/todo/mips-psx-fit-in-2-mib.md`).
