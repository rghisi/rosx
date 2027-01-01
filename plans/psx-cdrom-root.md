# psx CD-ROM root — the apps live on a read-only disc, RAM holds the kernel and what runs

> **Status:** planned (2026-12-29). Written against `main@c16b3bc`. Nothing in this plan is built yet.
> **Depends on:** `plans/irq-lines-per-port.md`, delivered first in its own PR.
> **Origin:** the maintainer's request after the psx port (`plans/mips-psx-port.md`): move the app set out of the in-RAM ROM onto the CD-ROM.
> **Evidence base:** `docs/architecture/{psx,boot-plan,disk-and-blockd,vfs,fs-engines,kstatsd-and-rom,memory}.md`, `arch/mips/`, `apps/{blockd,shell}`, `fs/iso9660/src/volume.rs`, `system/src/{irq,boot_disk}.rs`, a `cargo xtask build psx` on the base commit, PCSX-Redux sources on its `main` branch (not the pinned build), and the psx-spx hardware reference (`cdromdrive.md`, branch `stable`).
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first.

## Goal

A. The psx disc holds every psx app in an ISO9660 volume, mounted read-only as `/`, with a ramfs at `/tmp`.
B. The ROM holds only the bootstrap set and is released after boot. No app is copied into RAM until it runs.
C. The five apps trimmed for capacity (`snake`, `tetris`, `stress`, `bench`, `fsbench`) and `conway` come back.

Maintainer's choices: CD as `/` with `/tmp` in RAM; emulator first, with a path to a real console; the trimmed apps return in this step.

No change to the syscall ABI, `protocol/*` or the 486 floor. `system/src/boot_disk.rs` changes its rosters only. New `unsafe` is expected only if `usrlib`'s `IoWindow` cannot express the register accesses.

## Today

- The ROM is 2,321,487 bytes (31 entries) and the kernel body in the PS-EXE is 331,776 bytes.
- The ROM stays held until `init` exits. `unpack.recipe` copies the apps into ramfs, where the copies stay (`arch/mips/psx/src/init.cfg`).
- `docs/decisions/psx-roster-capacity-trim.md` records 3305 KiB free at the prompt and the hand-off failure that forced the trim.
- Largest stripped ELFs in the ROM: `vfsd` 334,172, `shell` 141,816, `ted` 109,016, `init` 102,700.
- `vfsd` already mounts ISO9660 (`rxiso`), and `rxiso` asks for contiguous runs of blocks in one request.
- The shell reads an ELF in 4096-byte chunks (two disc sectors) into a growing `Vec`, then `LoadElf` copies it into the program block.
- `blockd` knows one provider source, `ata` (`apps/blockd/src/namespace.rs`, `provider_source`).
- `system::irq::is_subscribable` refuses IRQ 2, the PlayStation CD-ROM line. `plans/irq-lines-per-port.md` removes that limit; this plan starts after it lands.
- `psx-runner` passes no disc to the emulator.

## Design

### Shape

```
vfsd (rxiso, "/") -> blockd (cd0d0) -> cdd (block family) -> CD-ROM registers
```

`cdd` is a user daemon like `atad`. This keeps "block devices come only from `blockd`" and keeps device semantics out of the kernel.

### `apps/cdd`

- Wins the window `0x1f80_1800`, length 4, `IoSpace::Memory`, through `IoAcquire`. The psx `IO_POOL` gains that entry.
- Serves the generic block family: `Probe` (2048-byte blocks), `Read`, `Flush` (no effect). `Write` answers `BlockError::Unsupported`. No wire change.
- Splits into a pure part (MSF/BCD addressing, sector header check, retry state) and a register part behind a trait, so unit tests drive every branch with a fake drive.

### Rules that make it work on a console too

| Rule | Why |
|---|---|
| Wait for `BUSYSTS` = 0 and no pending interrupt before a command; acknowledge every interrupt | psx-spx: a command sent early is unpredictable |
| Read `HINTSTS` twice before acting on it | psx-spx: a single read can glitch |
| Read whole sectors (`Setmode` bit 5, 924h bytes) and compare each header address with the wanted one | A sector read too late is skipped with no error flag |
| Take the data offset from the header's mode byte (mode 1 or mode 2 form 1) | An emulated 2048-byte image and a burned disc can differ |
| On `INT5`, a wrong address or a time-out: stop, seek again, at most 3 retries, then `BlockError::Device` | The reference leaves retry to the driver |
| Send `Init` at start and assume no state left by the BIOS | The load path differs between emulator and console |
| DMA channel 3, implemented by `plans/psx-cdrom-dma.md` M2 | The kernel enables the channel; `cdd` programs only its granted window |
| Start at double speed, as measured by `plans/psx-cdrom-dma.md` M4 | The pinned emulator's idle and load A/B favored double speed; real hardware is untested |

### Waiting

`cdd` is interrupt-driven on IRQ 2. It subscribes with `IrqSubscribe` and waits on the event source and a time-out timer in one waitset, as `uartd` does. On each event it reads the cause from `HINTSTS`, handles it (for `INT1`: takes the sector), acknowledges the drive with `HCLRCTL`, and only then calls `IrqClear`. The kernel clears `I_STAT` and keeps the line masked until that call, so an edge that arrives in between stays latched.

Between a sector's `INT1` and the daemon running there is an IPC wake and maybe another task's time slice. The header check catches a sector lost that way; M5 counts how often it happens.

### The disc

- `xtask` writes `target/rosx-psx-user/disc.iso`: ISO9660 level 1, the `APP_DIRECTORIES` layout (`/bin`, `/srv`, `/games`, ...) and an empty `/tmp`.
- The writer is our own code, so build and CI gain no host tool. A unit test mounts its output with `rxiso` and compares every name, size and byte (`rxiso` as a dev-dependency of `xtask`).
- App names are at most 8 characters today. The writer refuses a longer one by name.

### Rosters

- `PSX_ROM_APPS`: `init`, `shell`, `vfsd`, `inputd`, `sio1d`, `cdd`, `blockd`, `attach`, `mount`.
- `PSX_APPS` (the disc): `RISCV64_APPS` plus `sio1d`, `cdd`, `blockd`, `attach`, minus `uartd` and `ipcprobe` (no network stack).

### Boot plan

```
service rom:vfsd vfs
service rom:inputd input
service rom:sio1d sio/sio1d0
service rom:cdd <class, settled at M0>
service rom:blockd block
run rom:attach cd
run rom:mount cd0d0 /
run rom:mount ram /tmp
handoff /bin/shell
handoff rom:shell
```

A missing or unreadable disc leaves the ROM shell, as a missing disk does on x86.

## Milestones

### M0 — spike and pin

- On the pinned emulator, with `-iso` and `-loadexe` together, read sector 16, waking on IRQ 2. Record: whether a 2048-byte `.iso` is accepted without a cue file, the header the emulator builds in 924h mode, and whether `Init` works after `-loadexe`, and that each drive interrupt reaches a subscribed task once. The spike code is not committed.
- Settle the IPC class `cdd` binds and the probe string in `init.cfg`.
- List the integration cases that write outside `/tmp` on psx (`ram_root.rs` is one candidate).
- Record the baseline: `mem` at the prompt and the time to launch `shell`, `echo` and `ted`.

Gate: `cargo xtask check`; the findings in the impl file. If the emulator cannot serve data sectors, stop and ask.

### M1 — the disc image

The ISO writer in `xtask`, its `rxiso` round-trip test, and `cargo xtask build psx` producing `disc.iso`.
Gate: `cargo xtask check`.

### M2 — the runner attaches the disc

`psx-runner` passes `-iso` and refuses a missing image by name. CI `build-psx` uploads it and `test-psx-integration` downloads it.
Gate: `cargo xtask check`; the psx suite (command in `docs/architecture/psx.md`) passes unchanged.

### M3 — `cdd` and the `blockd` provider

`apps/cdd` with a `help` spec, the `IO_POOL` entry, a `cd` source in `blockd` (the provider type is already generic; rename `AtaProvider`). `cdd`, `blockd` and `attach` join the psx ROM. The boot plan does not change yet.
Gate: `cargo xtask check`; a psx integration case that runs `attach cd`, mounts the volume under a directory and compares one file's length with the built app.

### M4 — boot from the disc

The new boot plan, the two rosters, no `unpack.recipe` on psx, the returned apps, and the tests that wrote outside `/tmp`. Update `docs/architecture/{psx,boot-plan,kstatsd-and-rom,disk-and-blockd,boot-media-and-harness}.md` and the psx lines in `AGENTS.md`. Mark `docs/decisions/psx-roster-capacity-trim.md` superseded.
Gate: `cargo xtask check`; the full psx suite; each returned app launches.

### M5 — measure, then tune

Compare `mem` and launch times with M0. Then, only where a number calls for it, one commit each: size the shell's read buffer from the file length; keep the drive reading ahead for sequential requests; double speed. Record free RAM against 2 MiB in `docs/todo/mips-psx-fit-in-2-mib.md`.
Gate: `cargo xtask check`; the values in the impl file.

### V — merge evidence

`cargo xtask verify` and the psx suite, through the `xtask-verify` skill, on the final head.

## Path to a real console

This plan claims the emulator only. The driver rules above are there so the driver does not need a rewrite. Still open after this plan:

| Gap | Note |
|---|---|
| RAM | Retail has 2 MiB; the port runs with 8. The largest gap. |
| Disc authentication | An unlicensed burned disc fails `ReadN`. It needs a modchip or a load path that unlocks the drive. **Unverified:** which works; test on the console. |
| Loading the kernel | From the disc needs `SYSTEM.CNF` and a PS-EXE on the image; over serial needs a loader. |
| Drive timing registers | `0x1f80_1018` and `0x1f80_1020` are assumed set by the BIOS. **Unverified:** check on the console. |
| CPU hazards | `docs/todo/mips-psx-real-hardware.md`, `docs/decisions/mips-psx-hilo-hazard-accepted.md`. |

## Out of scope

The rows above except CD-ROM DMA, which `plans/psx-cdrom-dma.md` now handles; other DMA; CD audio and XA; writing to a disc; streaming `LoadElf` from a file (an ABI change); controllers, graphics and sound (`docs/todo/mips-psx-devices.md`).
