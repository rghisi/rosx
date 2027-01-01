# MIPS-I on PCSX-Redux (psx)

The PlayStation port: a MIPS-I kernel (`cpu mips1`, little-endian, soft
float, O32) running on the pinned PCSX-Redux emulator, with the shell over
SIO1 and 8 MiB of dev memory. There is no real hardware and no second
emulator: **every behaviour claim on this port is an emulator claim** —
what the pinned PCSX-Redux build does, nothing more. The port's evidence
lives in `plans/mips-psx-port-impl.md`.

## Invariants

- The kernel links at `0x8001_0000` (`KERNEL_LOAD_ADDR` in
  `arch/mips/psx-runner`); the runner packs one PS-EXE from the kernel ELF
  and the ROM image — entry from the ELF header, the ROM appended behind
  `.bss` at the linker's `_rom_base` — and PCSX-Redux runs it headless
  (`-loadexe <psexe> -iso <disc> -run`). The RAM window starts at `0x8000_0000` and is
  at most 8 MiB; the real size is probed at boot by asking the emulator
  (`RAM_SIZE_REG` at `0x1f80_1060`) and confirming by aliasing — a write
  above the real size lands back at the base, and the probe saves and
  restores every word it touches.
- **Build flags are correctness flags, not optimisations.** The target
  JSONs (`arch/mips/psx/rosx-psx.json`, `rosx-psx-user.json`) carry
  `cpu mips1`, `+soft-float`, `max-atomic-width: 32`, `atomic-cas: true`,
  `os: "none"` and `-mno-check-zero-division`; the kernel is static, user
  ELFs are PIC. `.cargo/config.toml` gives the kernel
  `-C passes=lower-atomic` plus `-disable-mips-delay-filler`, and the user
  target adds `-Tlinker.ld --pie` and `-zmax-page-size=4096`; app ELFs are
  stripped before ROM packing. Each flag carries meaning on this ISA —
  change one and the binary changes meaning on the machine, and an exported
  `RUSTFLAGS` still replaces the per-target flags (the standing trap).
- **Kernel atomics are lowered; user atomics are emulated**
  (`docs/decisions/mips-psx-atomics-lowered-in-kernel-emulated-in-user.md`).
  The PS1 has no `ll`/`sc`. The kernel builds with `passes=lower-atomic`,
  so its atomics become ordinary load/store sequences — correct only with
  IF=0, which is why every kernel read-modify-write lives inside the
  interrupt-off discipline (`docs/architecture/scheduling-and-interrupts.md`).
  User ELFs keep real `ll`/`sc` and the trap handler emulates them through
  the coprocessor-unusable exception (the handler takes it only when the
  `CE` field is 0) and the `LLSC_LINK` word. The pinned emulator dispatches
  `ll`/`sc` by the opcode field alone (`psxLSCz` is
  `copUsable((code>>26)&3)`, cop 0 for both opcodes), so `llsc::classify`
  keys on opcodes `0x30`/`0x38` — the words LLVM emits are
  `0xc2a10000`/`0xe2a20000`. The spike's hand-written words
  `0xc4880000`/`0xe4880000` are not what user code executes; the
  classifier test pins them (and the other cop-Z opcodes) as `Neither`.
- The tick is root counter 2 (`RCNT2` at `0x1f80_1124`/`0x1f80_1128`,
  one-shot and regenerate modes, period 42336) delivering IRQ line 6 every
  10 ms; system time is a high/low `AtomicU32` pair read with a
  high-low-high retry — this ISA has no 64-bit atomics
  (`max-atomic-width: 32`), the same shape riscv32 uses.
- The user-visible IRQ set is `psx::USER_IRQ_LINES` — the wired lines
  0–10 minus the kernel tick's line 6 (`TICK_IRQ`); the kernel enforces
  it on subscribe and clear (`docs/architecture/scheduling-and-interrupts.md`),
  so a user task cannot subscribe the tick and stop the port's only clock.
- The syscall edge is the `syscall` instruction (EXC_SYSCALL, cause 8):
  the number rides `v0`, the arguments `a0..a3`, the result returns in
  `v0`, `EPC` advances by 4 and IE is restored — `handle_syscall` only
  routes (`docs/architecture/syscall-edge.md`). The trap frame is 37 words
  (148 bytes) on the interrupted task's stack; the prologue touches only
  `$sp` and the saved registers — `addiu $sp, $sp, -FRAME_BYTES`, stores
  through `$sp` — because building the frame base into any other register
  first would clobber that register's live value before its slot records
  it. `exc_install` parks a
  two-word trampoline at `0x8000_0080` (the BEV=0 general vector) with
  Status IM2 and IE/EXL clear; IE rises only at `Kernel::start`.
- Console output is the kernel writing SIO1 (`0x1f80_1050`, Raw mode at
  the default baud) — before `sio::init` output falls back to the debug
  port `0x1f80_2080`. Console *input* is `sio1d`: the kernel owns the
  SIO1 bring-up, the daemon polls `SR.RXRDY` (the port delivers no SIO1
  interrupt; moving `sio1d` to IRQ 8 is out of scope) and pushes decoded
  keys to `inputd`
  (`docs/architecture/input.md`). The harness reaches the same SIO1
  through the emulator's TCP server (default port 45761,
  `ROSX_PCSX_SIO1_PORT` overrides).
- There is no boot disk and no NIC on this port; the CD-ROM is the boot
  medium: the boot plan starts `cdd`, `blockd` and `attach`, mounts the
  disc read-only as `/` and a ramfs at `/tmp`, and hands off to
  `/bin/shell` — the ROM's `shell` is the fallback, so a missing or
  unreadable disc degrades to the ROM shell by the plan grammar's
  log-and-continue. `cdd` starts in double-speed 924h mode (`0xA0`);
  the choice is pinned by the PSX-emulator A/B in
  `docs/decisions/psx-cdd-drive-speed.md`, not by hardware evidence. The app set lives on the disc, not in RAM: no
  `unpack.recipe` rides the psx ROM. The ROM is a `Held` block the
  allocator can never hand out, and `RomMap` assumes the flat address
  space — there is no MMU here either. Two rosters: `PSX_ROM_APPS` (the
  nine the ROM packs — the bootstrap set plus `sio1d`, `cdd`,
  `blockd`) and `PSX_APPS` (the disc, 38 apps: the riscv64 set with
  `uartd` swapped for `sio1d`, minus `ipcprobe` (the only app pulling in
  `ip-protocol`/`tcp-protocol`, and psx has no network stack), plus the
  CD-ROM stack `cdd`, `blockd` and `attach`) — the five capacity trims
  and `conway` returned with the disc root
  (`docs/decisions/psx-roster-capacity-trim.md`, superseded).
- The 8 MiB dev memory is both the emulator's ceiling (PCSX-Redux offers
  only `-8mb` and `-2mb`) and the port's chosen setting
  (`docs/decisions/mips-psx-develops-with-8-mib.md`); fitting the 2 MiB
  retail machine is out of scope (`docs/todo/mips-psx-fit-in-2-mib.md`).
- The kernel owns `DPCR` (`0x1f80_10f0`) and enables CD-ROM DMA channel 3
  at boot, preserving every other field. `cdd` programs channel 3 only
  through its granted `MADR`/`BCR`/`CHCR` window (`0x1f80_10b0`, len `0x0c`);
  no user task can write `DPCR`.
- MMIO device windows are granted through `IoAcquire` against the arch's
  fixed `Platform::IO_POOL`, whose three entries name the SIO1 window
  (`0x1f80_1050`, len `0x10`, `IoSpace::Memory`), the CD-ROM register
  window (`0x1f80_1800`, len `0x4`, `IoSpace::Memory`), and the channel 3
  window (`0x1f80_10b0`, len `0x0c`, `IoSpace::Memory`); `sio1d` and `cdd`
  hold their SIO1/CD windows for the daemon's life via
  `IoWindow::acquire_memory`, so a probe of either answers busy. The channel
  3 window is reserved for `cdd`'s DMA path.
- Real hardware is untested: the HI/LO one-instruction-late commit hazard
  is accepted (`docs/decisions/mips-psx-hilo-hazard-accepted.md`), and
  controllers, graphics and sound are out of scope
  (`docs/todo/mips-psx-devices.md`); the CD-ROM drive is served by `cdd`
  against the emulator's CD engine and is the port's boot medium. The
  MIPS I audit (`run_check_isa_mips`
  in `xtask/src/check_isa.rs`, run by the gate) disassembles the kernel and
  the user ELFs with `llvm-objdump -d -z`, refuses mnemonics outside MIPS I
  (`ll`/`sc` refused in the kernel, allowed in user ELFs), and refuses a
  load or `mfc0`/`mfc2` whose result the instruction executed immediately
  after it reads — the one-instruction-late commit — following branch
  targets and fall-through; `lwl`/`lwr` pairs are legal and HI/LO is not
  checked. The 486 feature floor and the x86 ISA audits do not apply.

## Design

**Boot chain.** The runner packs the PS-EXE from the kernel ELF and the
ROM image on demand (`pack_psexe`, pinned header layout, entry from the
ELF header at `0x8001_0000`); the disc image (`target/rosx-psx-user/disc.iso`,
written by `cargo xtask build psx` with the workspace's own ISO 9660 writer)
is attached with `-iso`, and a missing one is refused by name before any
command is built; PCSX-Redux runs it with
`-no-gui-log -no-ui -interpreter -8mb -bios <install>/usr/share/pcsx-redux/resources/openbios.bin -loadexe <psexe> -iso <disc> -run -portable <dir>`.
`kernel_main` installs the exceptions (`exc_install`), probes RAM, sizes
the ROM window (a lenient walk to the top of RAM, then the exact length
from the pure walk — the parse allocates and the allocator needs the
bootstrapped manager, so `kernel::rom::validate` re-parses the exact slice
after bootstrap), builds the boot memory blocks (free from `kernel_end` to
the ROM, the ROM `Held`, free from the ROM to the top of RAM), brings SIO1
up, bootstraps the memory manager, schedules `kstatsd` and `kpiped`, loads
`init` with `rom:init.cfg` as its only argument, and starts the kernel.
The boot plan is the port's ten steps: five services (`vfsd`, `inputd`,
`sio1d`, `cdd`, `blockd`), `run rom:attach cd`, the two mounts (`cd0d0`
at `/`, `ram` at `/tmp`) and the `/bin/shell` → `rom:shell` hand-off
pair.

**Machine seams.** Every `unsafe` seam — the CP0 Status/Cause/EPC
accessors, the trap frame handover, the `I_STAT`/`I_MASK`/`RCNT2` MMIO,
the SIO1 register frame, the `ll`/`sc` emulation link, the exception and
context-switch assembly — lives in `arch/mips/psx/` behind safe wrappers,
with its rationale in `docs/rationale/mips-psx-machine-seams.md` and the
baseline record in the `docs/decisions/gate-baseline-unsafe-raised-*`
files. The pinned emulator commits `mfhi`/`mflo`/`mfc0`/`lw` results one
instruction late; every consumer in the trap path sits at least three
instructions past its producer.

**Platform treaty.** `arch/mips/psx-runner` implements `PlatformRunner`:
the pinned headless command above, the `BootMedium::Disk` PS-EXE packed on
demand from the kernel ELF and the ROM (it refuses the bare kernel ELF by
name), and refusals by name for data disks and NICs
(`FlowSupport { boot_disk: false }`, so the boot plan, the ROM unpack and
the harness guards all key off the fact, not an arch-name check). The
emulator is a pinned download — Linux x86_64 only — extracted under
`target/tools/pcsx-redux/<PINNED_VERSION>`; `ROSX_PCSX_REDUX` points at an
already-extracted install and skips the download. Before each session,
`prepare` removes the stale `/dev/shm/pcsx-redux-wram-*` working-RAM
files whose PID is no longer running: a session the harness kills leaks
its file, and a full tmpfs makes every later session die with `SIGBUS`
on first touch (`plans/irq-lines-per-port-impl.md`, V).

**Updating the emulator pin.** Bump the four constants in
`arch/mips/psx-runner/src/lib.rs` — `PINNED_VERSION`, `PINNED_URL`,
`PINNED_SHA256` (of the zip) and `APPIMAGE_MEMBER` — to the new release.
The runner's stale working-RAM cleanup keys off the file name the
emulator creates (`WRAM_PREFIX`, `pcsx-redux-wram-` under `/dev/shm`);
verify the new emulator still uses that name — `strace -f -e trace=openat
cargo xtask run psx` or a session's `/dev/shm` listing — and update
`WRAM_PREFIX` if it changed, or the cleanup silently removes nothing and
the tmpfs fills again.
CI parses the pin from that source (the YAML duplicates nothing) and keys
the emulator cache on the sha256, so a new pin is a new cache entry and a
cache hit skips the download entirely. The BIOS ships inside the same
package (`openbios.bin` under `usr/share/pcsx-redux/resources/`), so there
is no separate BIOS pin. Verify on the new emulator before merging:
`cargo xtask build psx`, then the literal psx suite command.

**Harness.** The integration suite runs on psx through the same
`SharedSession`/`QemuSession` path as the other ports; the console pair is
the emulator's SIO1 TCP server. Every test file is classified — what runs,
what skips with a stated reason, what is ignored — in the M4 table of
`plans/mips-psx-port-impl.md`.

**CI.** `ci.yml` carries `build-psx` (uploads the kernel ELF, the ROM
image and the disc image — together the boot medium; the PS-EXE is packed
on demand and the emulator is a download, not a repository artifact) and
`test-psx-integration` (resolves the pin from the runner source, caches
the extracted install under `<os>-pcsx-redux-<sha256>` and points
`ROSX_PCSX_REDUX` at it).
