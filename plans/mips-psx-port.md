# MIPS I PlayStation port on PCSX-Redux — a shell over the serial port, 8 MiB for development

> **Status:** planned (2026-12-23). Written against `main@2f125ef`. Nothing in this plan is built yet. **Execute only after the riscv32 port (PR #251) has been built and merged.**
> **Origin:** the maintainer asked for a MIPS port as the foundation for a PlayStation 1 port. The evaluation is `plans/mips-ps1-tooling-assessment.md`; the maintainer then chose PCSX-Redux as the harness, 8 MiB of development memory, `ll`/`sc` emulation where needed, and a serial-only first scope.
> **Evidence base:** `plans/mips-ps1-tooling-assessment.md`; throw-away spikes of 2026-12-23 (not in the repo); `kernel/src/elf/mod.rs`, `kernel/src/platform/{platform,cpu,elf}.rs`, `arch/riscv/{riscv64,riscv-runner}`, `arch/runner-core`, `arch/runner-registry`, `xtask/src/main.rs`, `usrlib/src/{runtime.rs,arch/}`; `plans/riscv32-virt-port.md` on PR #251; the PCSX-Redux source at `b9df8e0d`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `plans/mips-ps1-tooling-assessment.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/riscv64-virt.md` and the architecture doc of each subsystem you touch first.

## Goal

A. A `psx` port boots on PCSX-Redux with 8 MiB: MIPS I kernel, `init` from the ROM, a ramfs root, the app set unpacked from the ROM, a shell over the PS1 serial port (SIO1).

B. The integration harness and CI cover `psx` as they cover the riscv ports. The runner downloads a pinned PCSX-Redux itself, locally and in CI.

C. `cargo xtask check` refuses illegal instructions and load-delay hazards in `psx` binaries.

What does not change: `system`, `protocol/*`, syscall numbers and wire formats, the x86 and riscv ports, the 486 floor. Two interfaces change: ELF loading gains MIPS GOT relocation (`ElfArch`), and `PlatformRunner` stops being QEMU-specific. New `unsafe` tokens are expected and follow `record-unsafe-or-baseline-raise`.

## Today

Measured in spikes on 2026-12-23 unless marked **Unverified:**. No real hardware.

- **Toolchain.** `mipsel-sony-psx` is tier 3, has `max-atomic-width: 0` and `os: "psx"`. A custom JSON (`cpu: mips1`, `os: "none"`, atomics on) builds `kernel` and the apps with a stub `usrlib/src/arch/mips.rs`.
- **Atomics.** With atomics on, LLVM emits `ll`/`sc`, which the PS1 lacks; `ll` traps with Cause 11. `-C passes=lower-atomic` removes them (0 left in `kernel`, `core`, `alloc`). LLVM 23 has no libcall alternative.
- **Miscompile.** The delay-slot filler breaks the load delay: `core`'s `char` formatting printed wrong bytes. Present on `nightly-2026-10-03` and `nightly` 2026-12-22. `-C llvm-args=-disable-mips-delay-filler` left no load-delay hit in the apps.
- **HI/LO.** 340+ places write HI/LO within two instructions of `mfhi`/`mflo`. No flag fixes it (`docs/decisions/mips-psx-hilo-hazard-accepted.md`).
- **Assembler.** `rfe` is rejected; `.word 0x42000010` works. MIPS inline asm needs `asm_experimental_arch`; `clobber_abi` is unsupported.
- **Loader.** `apply_relocations32` reads `DT_REL`/`DT_RELSZ` only. A MIPS PIE also has local GOT entries with no relocation entry (`shell`: 184 slots, 89 `R_MIPS_REL32`), and each function computes `$gp` from `$t9`.
- **PCSX-Redux** `b9df8e0d` (Linux x86_64 AppImage, run with `--appimage-extract`, bundled `openbios.bin`) runs without a display: `-cli -testmode -interpreter -bios <openbios.bin> -loadexe <exe> -run`; `-8mb` gives 8 MiB; a byte at `0x1f802080` reaches stdout; a halfword at `0x1f802082` sets the exit code. A boot of a small image takes about 0.7 s.
- **Serial.** The source has `-sio1-server` and `-sio1-port` (TCP, default 6699), a `SIO1Mode` setting (`Protobuf` default, `Raw`) and IRQ 8. **Unverified:** that raw mode can be selected headless and that bytes move both ways.
- **Size.** 38 apps of the riscv64 roster: 7.8 MB as linked today, 5.8 MB with `-zmax-page-size=4096`, 3.0 MB also stripped. **Unverified:** that a stripped PIE loads and runs.
- **Unverified (M0 settles each):** a PS-EXE of kernel plus ROM (about 4 MB) loads; a relocated PIE app runs; indirect calls from the kernel enter user code with `$t9` set; `sc` traps like `ll`; the interrupt controller (`I_STAT` `0x1F801070`, `I_MASK` `0x1F801074`, SR `IM2`), root counter 2 and SIO1 registers (`0x1F801050`–`0x1F80105E`) behave as the PCSX-Redux source says; no kernel read-modify-write atomic runs with interrupts on (kernel-hosted `kstatsd`/`kpiped` and `idle_entry` included); CI's `ubuntu-latest` can run the AppImage's binary.

## Design

**Layout.** `arch/mips/psx` (package `psx`: boot and exception assembly, `Cpu`, `ElfArch`, interrupt controller, tick, `ll`/`sc` emulation, `main.rs`, `linker.ld`, `init.cfg`, `rosx-psx.json`, `rosx-psx-user.json`), `arch/mips/psx-runner`, `usrlib/src/arch/mips.rs`. No `mips-generic` crate until a second MIPS port needs one. `psx` depends on what `riscv64` depends on, minus `riscv-generic`; `psx-runner` on `runner-core`. Add the `xtask/arch-rules.txt` rows with the crates. `HAZARD_ROOTS` gains `arch/mips/psx/`.

**Build flags** (`.cargo/config.toml`, per target; an exported `RUSTFLAGS` replaces them): kernel `-C passes=lower-atomic -C llvm-args=-disable-mips-delay-filler`; user `-C llvm-args=-disable-mips-delay-filler -C link-arg=-zmax-page-size=4096` plus the linker-script and `--pie` args. App ELFs are stripped before ROM packing. Both JSONs: `cpu mips1`, soft float, `max-atomic-width: 32`, `atomic-cas: true`, `os: "none"`; kernel static, user PIC.

**Atomics** (`docs/decisions/mips-psx-atomics-lowered-in-kernel-emulated-in-user.md`). The kernel relies on the invariant that kernel code runs with IF=0 on one core. User space keeps `ll`/`sc`; the exception handler emulates them on Coprocessor Unusable: decode at EPC, apply to the saved register frame, keep one link flag that every exception return and context switch clears, step EPC. A fault in a branch delay slot (`Cause.BD`) is refused loudly: with the filler off, slots hold no `ll`/`sc`. The decode is a pure, host-tested function.

**Exceptions and tick.** The kernel takes over the vector at `0x80000080` and flushes the instruction cache (BIOS `FlushCache`) before the first exception. One entry saves every register including `$gp`, `HI`, `LO`; `$k0`/`$k1` are the scratch registers. Syscall edge: `syscall`, number in `$v0`, arguments `$a0`–`$a3`, result `$v0`. Tick: root counter 2 at 100 Hz. Time is held in 32-bit words, as the riscv32 port does; no `AtomicU64`. Everything, user tasks included, runs in kernel mode: there is no MMU.

**Memory.** RAM size comes from an aliasing probe at boot, never from a constant: under 2 MiB, writes above it land lower, and `RAM_SIZE` reads the same either way. The probe saves and restores the words it touches. The same image must boot or fail with a message on 2 MiB.

**Boot image.** `psx-runner` packs one PS-EXE: the kernel's loadable segments at `0x80010000`, zero fill through `.bss`, then the ROM at the next 4 KiB boundary. The kernel finds the ROM from its end symbol and checks the ROM magic; the block is `Held` until `RomRelease`, as on riscv64. The ROM is not linked into the kernel. Conversion uses `llvm-objcopy` from the pinned `llvm-tools-preview` component.

**Console.** Early kernel output goes to the emulator port `0x1f802080` (emulator only; say so in the arch doc). From M3, console output and input use SIO1: the kernel writes by polling; input is a driver daemon that pushes to `inputd`, as `uartd` does (`docs/architecture/input.md`). Reuse `uartd`'s ANSI decoding; put the SIO register logic in the daemon. SIO1 goes in `Platform::IO_POOL`.

**Loading user programs.** The kernel loader, which owns loading, passes the MIPS dynamic facts to the arch: for an image with `DT_MIPS_LOCAL_GOTNO` and `DT_PLTGOT`, add the load base to each local GOT entry. Shape it as one new `ElfArch` method with a no-op default so other ports do not change. An image with global GOT entries (`DT_MIPS_SYMTABNO` above `DT_MIPS_GOTSYM`) is rejected. `R_MIPS_REL32` (3) goes through the existing `REL` path. Entry must arrive with `$t9` holding the entry address; keep abicalls on in the kernel so indirect calls use `$25`, or add an entry trampoline if M0 shows otherwise.

**Runner and download** (`docs/decisions/pcsx-redux-is-a-pinned-download.md`). `PlatformRunner::qemu_command` becomes `emulator_command`, and the trait gains `prepare()` with a no-op default, called by `xtask run` and the harness before the command. `psx-runner`'s `prepare` uses `ROSX_PCSX_REDUX` (a directory holding an extracted install) when set; else, on Linux x86_64, fetches the pinned zip with `curl`, checks it with `sha256sum`, unpacks with `unzip` and `--appimage-extract` into `<target>/tools/pcsx-redux/<version>/`, via a temporary directory and a rename so parallel runs are safe; else fails naming the variable. No new Rust dependency. The pin:

- URL `https://distrib.app/storage/assets/4a1/e0d/cef/3838683bfacab6c0165447f4cf79f3ecf0f66664305025c8d81d7b7/PCSX-Redux-b9df8e0d-linux-x86_64.zip`
- version `b9df8e0d`, build id 1175
- sha256 `45e1a81c93cc213f7ff6d019543944ccb97b0f9172163fe22191fb130c6a9cdc`

The command always passes `-8mb`, `-interpreter` and `-testmode`.

**Hazard audit.** Extend `xtask/src/check_isa.rs` with a MIPS I audit of the `psx` kernel and user ELFs and add it to `gate_stages`. Disassemble with `llvm-objdump -d -z` (without `-z`, `nop`s are elided and the result is wrong). Refuse mnemonics outside MIPS I; refuse an instruction that reads a register loaded (or `mfc0`/`mfc2`) by the instruction executed just before it, following branch targets and fall-through; `lwl`/`lwr` pairs are legal. `ll`/`sc` are refused in the kernel and allowed in user ELFs. HI/LO is not checked. The classifier is pure and unit-tested, the miscompiled sequence in the assessment among its cases.

## Milestones

### M0 — preconditions (hard stop)
Nothing after M0 starts until every item passes. If one fails, stop and report.
- PR #251 is merged; rebase this plan's facts on it (loader, runner, roster selection, 32-bit time, harness arch lists) and record what differs. Check PR #245 (user entry at `_start`) and PR #247 (`MemoryModel` on `Platform`); if merged, the port implements them.
- With scratch crates outside the repo, on the pinned PCSX-Redux: SIO1 raw mode selected headless and an echo both ways over TCP; a 4 MB PS-EXE with a ROM behind `.bss` loads and reads it; a stripped PIE user ELF, relocated by hand code (local GOT and `R_MIPS_REL32`), runs and prints; exception takeover, `syscall` plus `rfe`, root counter 2 and SIO IRQ 8 delivery; `sc` cause code; the emulation of one `ll`/`sc` pair.
- Audit the kernel for read-modify-write atomics reachable with interrupts on.
- In `kernel/src/elf`, unit tests that pin today's behaviour: an ELF32 image with `DT_MIPS_LOCAL_GOTNO` keeps its GOT unchanged (M3 flips it); the `REL` path keeps its test.
Gate: `cargo xtask check`; `cargo test -p kernel -- --test-threads=1`; spike transcripts in the impl file and each **Unverified:** claim settled or turned into a stop.

### M1 — the runner, the banner and the audit
`arch/mips/psx` skeleton (JSONs, linker script, `boot.S`, `main.rs`, memory probe, `0x1f802080` output), `arch/mips/psx-runner` with download, checksum and PS-EXE packing, the trait rename, registry, `.cargo/config.toml`, `xtask` arch wiring, the MIPS audit in the gate, ELF stripping for this arch.
Gate: `cargo xtask check`; `cargo test -p runner-registry -p psx-runner`; `cargo xtask build psx`; `cargo xtask run psx` prints the kernel banner and the probed RAM size, from a clean `target/tools` (download path) and with `ROSX_PCSX_REDUX` set.

### M2 — exceptions, tick, context switch, syscalls
Exception entry and dispatch, `Cpu`, interrupt controller, root-counter tick, kernel-hosted tasks running.
Gate: `cargo xtask check`; `cargo test -p kernel -- --test-threads=1`; by hand the boot reaches the scheduler with ticks advancing, no `[IRQGUARD]`, no panic, a silent stack watermark tripwire.

### M3 — user space and the shell
`usrlib/src/arch/mips.rs`, the loader's GOT relocation with its tests, `ll`/`sc` emulation with host tests, the SIO1 input driver and console, `init.cfg` and the ram root, the roster without disk and NIC drivers.
Gate: `cargo xtask check`; `cargo test -p kernel -- --test-threads=1`; by hand `cargo xtask run psx` shows the shell, echoes typed input, runs `threads` and a pipeline.

### M4 — harness and CI
`psx` in `tests-integration` (arch list, a console pair over SIO1 TCP with a free port per session), per-arch match arms, every file under `tests-integration/tests/` classified as runs, skipped with a reason, or fails with a todo; CI build and integration jobs, caching the download by its sha256. Measure peak memory at boot and record it.
Gate: `cargo xtask check`; `ROSX_ARCH=psx ROSX_KERNEL_ELF=<absolute path> cargo test -p tests-integration -- --test-threads=1` green for each file marked "runs"; the other arches unchanged; the CI run is green.

### M5 — docs and records
`docs/architecture/psx.md` with invariants (build flags are correctness flags; kernel atomics need IF=0; emulator-only claims; PCSX-Redux pin update steps); the `AGENTS.md` invariant line and platform status as a proposal, landing after approval in its own commit; the `retro` report.
Gate: `cargo xtask check`.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill on the final head, plus the `psx` integration run; record the verdict lines. Claim emulator results only.

## Out of scope

- CD-ROM, controllers, graphics, sound: `docs/todo/mips-psx-devices.md`.
- Fitting 2 MiB: `docs/todo/mips-psx-fit-in-2-mib.md`.
- Real hardware and its HI/LO and `ll` behaviour: `docs/todo/mips-psx-real-hardware.md`.
- A release package, networking, a disk root, other host platforms for the download, and reporting the miscompile upstream (needs the maintainer's say-so).
