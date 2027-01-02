# PSX expansion board emulation — RAM, storage and Ethernet on PCSX-Redux

> **Status:** planned (2027-01-02). Written against `main@668c14a`. Nothing in this plan is built yet.
> **Origin:** the maintainer wants networking on psx and a custom expansion board; the board is designed in `docs/psx-expansion-board.md`.
> **Evidence base:** `docs/psx-expansion-board.md`, `docs/architecture/{psx,network-and-ip,disk-and-blockd,design-review-checklist}.md`, `arch/mips/psx/src/{main,interrupts,interrupt_controller,virt}.rs`, `arch/mips/psx-runner/src/lib.rs`, `arch/runner-core/src/lib.rs`, `tests-integration/src/qemu.rs`, `apps/{blockd,cdd,ne2kd,ipd}`, `protocol/net/src/{client,wire}.rs`, `system/src/boot_disk.rs`, `xtask/{arch-rules,style-baseline}.txt`, and the source of PCSX-Redux `b9df8e0d` (`src/core/psxmem.cc`, `psxhw.cc`).
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/psx.md` and the design note first.

## Goal

A. A Lua model of the board that the psx runner loads on request.
B. RosX detects the board and uses its 8 MiB, its storage and its Ethernet.
C. Without the board, the port behaves as it does today.

No change to `protocol/*`, to the syscall ABI or to `kernel/` production code, and no third-party crate.

### Needs the maintainer's approval

Merging the plan PR approves both. Do not start M0 without that.

1. **`system/`:** `system/src/boot_disk.rs` gains `sdd` and `expnetd` in the directory table, and `sdd`, `expnetd`, `ipd`, `ip`, `tcpd`, `tcp` in `PSX_APPS` (M4, M6). No ABI or wire layout changes.
2. **An invariant's wording:** `docs/architecture/network-and-ip.md` and `AGENTS.md` say Ethernet semantics live in `ne2kd`. M6 rewords this to "in the NIC driver daemon (`ne2kd` on x86, `expnetd` on psx)". `ipd` stays the only L3 authority.

## Today

- The allocator gets main RAM only (`boot_memory`, `arch/mips/psx/src/main.rs`). `MemoryBlocks` holds up to 32 blocks, and `FreeListAllocator::new` links every free one.
- `IO_POOL` has three windows (SIO1, CD-ROM, DMA channel 3). IRQ10 is already in `USER_IRQ_LINES`; `eoi` clears the `I_STAT` bit.
- `psx_command` is a fixed vector with no `-dofile`; `write_sio_config` writes `pcsx.json`; `spec.nic` is refused with "psx has no network card".
- Tests reach the runner through `headless_command` in `tests-integration/src/qemu.rs`; the SIO port is passed by an environment variable set before the session (`set_psx_session_port`). Each file in `tests-integration/tests/` is its own process. psx-only files return early on other ports (`psx_returned_apps.rs`).
- `blockd` maps a service name to a source in `provider_source` (`ata`, `cd`).
- `Ne2k::connect` dials the class `ethernet`, so a second daemon serving that class needs no protocol change.
- `ip`, `ipd`, `tcp`, `tcpd` are not on the psx roster; `psx_roster_carries_thirty_eight_unique_apps` pins its size.
- `xtask/style-baseline.txt` holds `unsafe arch/mips/psx 30`.

Measured on the pinned emulator with standalone programs, not with RosX:

- With no PIO cartridge, accesses inside the `/CS0` window reach `UnknownMemoryRead(address, size)` and `UnknownMemoryWrite(address, size, value)`. Loads, stores and instruction fetches worked, up to 3 MiB into a 4 MiB window.
- A script moved 1300 bytes between guest code and a host TCP socket with `luv`.
- Writing bit 10 of `I_STAT` through `PCSX.getScratchPtr()` was visible to the guest.
- A DEV8 access past 128 bytes faults until `0x1F80101C` is widened. A read breakpoint there, with `-debugger` and `Debug` set, can supply the value.

**Unverified:**

- The allocator and every user-pointer path accept memory at `0x9F000000` (M0, M3).
- A write breakpoint can recover the stored value (M2).
- The CPU takes the interrupt when the script sets `I_STAT` (M5).
- `luv` UDP can join a multicast group inside the emulator (M6).
- `vfsd` mounts a FAT image from a 512-byte block device that `blockd` serves (M4: the x86 path does; check nothing there is ATA-specific).

## Design

- **The note is the contract.** `board.lua` implements the register table of `docs/psx-expansion-board.md`. A change to either updates both in one commit.
- **Script layout:** `arch/mips/psx-board/` with `board.lua` (hooks, dispatch), `ram.lua`, `registers.lua`, `storage.lua`, `net.lua`. Not a crate.
- **Opt-in by environment**, as the SIO port is: `ROSX_PSX_BOARD=1` adds `-debugger` and `-dofile <workspace>/arch/mips/psx-board/board.lua` and sets `Debug` in `pcsx.json`. `ROSX_PSX_BOARD_DISK=<file>` is the storage image; `ROSX_PSX_BOARD_NET=<group>:<port>` is the network. Unset, the command and the config are byte for byte today's.
- **Errors are loud.** PCSX-Redux deletes a hook that raises. Every hook and callback runs under `pcall` and prints `[BOARD] error: ...`; tests fail on that line.
- **Kernel side stays in `arch/mips/psx`.** A new `board.rs`: widen DEV8 (`0x1F80101C` = `0x000D1777`: 8 KiB, 16-bit), read `ID`; only if it matches, set DEV0 (`0x1F801008` = `0x00173422`) and add `0x9F000000`, length `0x7FF000`, as a second free block after main RAM. The last 4 KiB stay out (design note, "Memory rules"). The probe decision (`ID` to block or none) is a pure function in `arch/mips/psx/src/lib.rs` with unit tests.
- **Windows.** `IO_POOL` gains `(Memory, 0x1F802120, 0x20)` and `(Memory, 0x1F802140, 0x20)`. The kernel block and the mailbox are never granted; the mailbox test uses a third entry `(Memory, 0x1F802160, 0x20)`.
- **Drivers are daemons.** Each has its logic in a `lib.rs` behind a bus trait with a host-tested fake, as `ne2kd::dp8390::NicBus` does, and answers `help`.
- `sdd`: serves the block family as class `sd`, as `cdd` does for `cd`; `blockd` maps `sd` to `sd0`. It polls `STO_STATUS` through a timer, with no IRQ.
- `expnetd`: serves the `ethernet` class with the `ne2kd` face (`Mac`, `Send`, `Poll`, `Stats`, `Watch`), keeping its two disciplines: pushed data handles stay parked through `Service::push_holding`, and the serve loop is a `Selector` over parked receives. It is interrupt-driven on IRQ10: drain, acknowledge `NET_IRQ_STATUS`, `IrqClear`, then read `NET_STATUS` again before waiting.
- **Host network:** one Ethernet frame per UDP datagram on a multicast group, the shape the `ip_inject` witness reads.
- **Register emulation:** `docs/decisions/psx-board-registers-are-emulated-with-breakpoints.md`.

## Milestones

### M0 — pin the behaviour
- `kernel/src/memory/free_list_allocator.rs` tests: two separate free regions; allocate past the first, free, and check no coalescing across the gap.
- Record the psx integration suite on the unchanged head: counts and elapsed seconds.
- `grep` the syscall edge and `arch/mips/psx` for any assumption that user pointers are in main RAM; write the result in the evidence log.

Gate: `cargo xtask check` green; `ROSX_ARCH=psx` suite verdict through `xtask-verify`.

### M1 — load a board script on request
- `arch/mips/psx-runner/src/lib.rs`: read the three variables; build the extra arguments and config.
- `arch/mips/psx-board/board.lua` prints `[BOARD] loaded`.
- Tests: the pinned plain vector is unchanged; the board vector and config are pinned; a bad `ROSX_PSX_BOARD_NET` is refused by name.

Gate: `cargo test -p psx-runner`; `cargo xtask check`; a hand-run board session prints the line.

### M2 — the register file
- `registers.lua`: the kernel block and `MAILBOX`, reads and writes, through breakpoints.
- Prove writes first, with a throwaway guest program: recover the value from `PCSX.getRegisters()` by decoding the store at the PC, also for a store in a branch delay slot. If it cannot be done reliably, stop and ask before patching the emulator.
- `board.rs`: DEV8 widen and `ID` probe; print `[PSX] board <version>` when found. `IO_POOL` mailbox entry. `apps/mmio` today only acquires a window; add `mmio <base> <len> <value>`, which writes the 16-bit value at offset 0 and prints what it reads back, with its help spec updated. No new app.
- Update the decision record. Measure boot time with and without the debugger.

Gate: an integration case `tests-integration/tests/psx_board.rs` that sets `ROSX_PSX_BOARD`, sees the probe line and reads back a mailbox write; `cargo xtask check`.

### M3 — 8 MiB of expansion RAM
- `ram.lua`: a `ffi` buffer behind the window; sizes 1, 2 and 4; the boot header reads as zero.
- `board.rs`: DEV0 setup and the second block. Rationale doc entry and `unsafe` baseline record (`record-unsafe-or-baseline-raise`).

Gate: in `psx_board.rs`, `mem` reports at least 15 MiB total and a program runs after main RAM is exhausted (`stress` or repeated `threads`); the whole psx suite without the board keeps its M0 total; `cargo xtask check`.

### M4 — storage
- `storage.lua` over `ROSX_PSX_BOARD_DISK`; `apps/sdd`; `blockd` `SD_SERVICE`/`SD_SOURCE`; roster and directory table; `IO_POOL` storage window.
- The boot plan does not change: the test starts `sdd` by hand and runs `attach sd`.

Gate: `psx_board_storage.rs` mounts `sd0d0`, reads a file the host put in the image and, after the session, finds the file the guest wrote; `cargo test -p sdd -p blockd`; `cargo xtask check`.

### M5 — the interrupt
- `registers.lua` raises bit 10 of `I_STAT` while a block has a pending enabled bit, and raises it again only on a new edge, as the console does.

Gate: a throwaway check recorded in the evidence log, then the `expnetd` case in M6 as the lasting proof; if the CPU does not take the interrupt, stop and ask, with polling as the proposed fallback.

### M6 — Ethernet
- `net.lua` with `luv` UDP; `apps/expnetd`; `IO_POOL` network window; `ipd`, `ip`, `tcpd`, `tcp` on the psx disc; reword the network invariant and `docs/architecture/psx.md` "no NIC".
- Measure free memory at the prompt and the disc size with the new apps.

Gate: `psx_board_net.rs`: a host witness on the multicast group gets an ARP reply and an ICMP echo reply after `ip config`, and `tcp` to a port with no listener on the witness side reports the expected error; `cargo test -p expnetd`; `cargo xtask check`.

### V — merge evidence
Run the default `cargo xtask verify`, plus the `psx` port (the `xtask-verify` table), on the final head. Update `docs/architecture/psx.md` with the board. Record what is left to CI, and that `test-psx-integration` runs the board files.

## Out of scope

- The board itself, RP2350 firmware and the boot window (`BOOT`, loading RosX from the card).
- DMA: the emulator has no channel 5 transfer.
- Bus width, delays and `/WR1`: the emulator does not model them (`docs/todo/psx-expansion-board-hardware-checks.md`).
- Reaching the outside network (`docs/todo/psx-board-reach-the-outside-network.md`).
- Fitting the port in the retail 2 MiB of main RAM (`docs/todo/mips-psx-fit-in-2-mib.md`).
