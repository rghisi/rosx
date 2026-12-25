# RISC-V 32 port on QEMU `virt` — rv32imac, S-mode under OpenSBI, ramfs root, copy first and refactor later

> **Status:** planned (2026-12-23). Written against `main@1f6812f`. Nothing in this plan is built yet.
> **Origin:** the maintainer asked what a `riscv32` port would take after the `riscv64` port landed (PR #232), then decided on 2026-12-23: copy what the port needs instead of extracting to `riscv-generic`, time is a per-port solution, the floor is rv32imac, and the first iteration has no network and no block device. The toolchain check is a hard precondition and the first milestone.
> **Evidence base:** `arch/riscv/{riscv-generic,riscv64,riscv-runner}/**`, `docs/architecture/{riscv64-virt,486-baseline}.md`, `docs/decisions/riscv-*.md`, `docs/todo/riscv-*.md`, `plans/riscv64-virt-port{,-impl}.md`, `kernel/src/elf/mod.rs`, `kernel/src/task_stack.rs`, `usrlib/src/arch/*`, `xtask/src/{arch,check_style,main}.rs`, `xtask/arch-rules.txt`, `tests-integration/src/{arch,console/mod}.rs`, `.cargo/config.toml`, `.github/*`, and one throw-away toolchain probe (results under Today).
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/riscv64-virt.md` and the architecture doc of each subsystem you touch first.

## Goal

A. A `riscv32` port boots on `qemu-system-riscv32 -machine virt -cpu rv32` under OpenSBI: S-mode kernel, `init` from the `-initrd` ROM, a ramfs root, the app set unpacked from the ROM, the shell prompt over the UART. No block driver and no NIC on this port.

B. The port is a copy of `arch/riscv/riscv64` at 32-bit widths in a new `arch/riscv/riscv32` crate. Nothing is extracted to `riscv-generic` in this plan; `riscv-generic` changes only where a register width or a `cfg` forces it (Design, "Shared crate").

C. The integration harness, CI and the release package cover `riscv32` the way they cover `riscv64`, and the shared integration suites that run on `riscv64` run on `riscv32`.

What does not change: `system`, `protocol/*`, the syscall numbers and wire formats, the `Cpu`/`ElfArch`/`PortIo`/`InterruptController` traits, the x86 ports and the 486 floor, the single-hart S-mode model, the `ebreak` syscall edge. The one kernel change is ELF32 `RELA` support in the loader (M2). New `unsafe` tokens are expected (a copy of riscv64's seams) and follow `record-unsafe-or-baseline-raise`.

## Today

Verified on this tree on 2026-12-23 unless marked **Unverified:**

- **The riscv64 port is the template.** `arch/riscv/riscv64` holds `boot.S`, `trap.S`, `context_switching.S`, `cpu.rs`, `interrupts.rs`, `interrupt_controller.rs`, `elf_arch.rs`, `virt.rs`, `main.rs`, `linker.ld`, `init.cfg` and two target JSONs; about 700 lines. `arch/riscv/riscv-generic` holds `fdt`, `sbi`, `csr`, `plic`, `memmap`, `ansi_input`, `virt`.
- **64-bit assumptions in riscv64.** `boot.S` clears `.bss` with `sd`; `swap_context` and `trap.S` use `sd`/`ld` with a 120-byte switch frame and a 256-byte trap frame; `interrupts.rs` keeps `SYSTEM_TIME_MS`, `TIMEBASE_HZ` and `NEXT_DEADLINE` in `AtomicU64` and compares `scause` against `0x8000_0000_0000_0005` and `…09`; `elf_arch.rs` writes a `u64` for `R_RISCV_RELATIVE`; `riscv-generic::csr::read_time` returns `u64` from one `csrr time` and `sbi::set_timer` passes one register; every asm helper there is `#[cfg(target_arch = "riscv64")]`.
- **The 32-bit style gate.** `xtask/src/check_style.rs` `HAZARD_ROOTS` bans `f32`, `f64`, `AtomicU64` and `AtomicI64` under `kernel/`, `usrlib/`, `apps/`, `arch/x86/x86_32/` and `arch/x86/x86-generic/`. `riscv-generic` and `riscv64` are not in it today, and `riscv32` must be.
- **Kernel is 32-bit clean.** `kernel/src/task_stack.rs` branches on `target_pointer_width`; the ELF loader has an ELF32 path (`load_into32`, `apply_relocations32`) that reads **`DT_REL`/`DT_RELSZ` only** with an implicit addend (`kernel/src/elf/mod.rs`), which is what i386 uses.
- **Runner wiring.** `runner_registry::RUNNERS` holds three runners; `xtask/src/arch.rs` picks the app roster with `facts.name == "riscv64"`; `tests-integration` names `riscv64` in `src/arch.rs`, `src/console/mod.rs` and three test files (`mmio_probe.rs`, `boot_and_exit_status.rs`, `rom_release.rs`, whose ROM-size constant for riscv64 is `255650`); `.cargo/config.toml` has one `[target.rosx-*-user]` entry per arch.
- **Toolchain probe (throw-away, scratch crate, not in the repo).** With the pinned `nightly-2026-10-03`, a custom `rosx-riscv32.json` (`arch riscv32`, `llvm-target riscv32`, data layout `e-m:e-p:32:32-i64:64-n32-S128`, `target-pointer-width 32`, features `+m,+a,+c`, `llvm-abiname ilp32`, `max-atomic-width 32`, `code-model medium`, `rust-lld`) builds `core`, `alloc` and `compiler_builtins` with `-Zbuild-std=core,alloc,compiler_builtins -Zbuild-std-features=compiler-builtins-mem -Zjson-target-spec`; a `no_std` binary using an `AtomicU32` links with a linker script at `0x80400000` and `file` reports `ELF 32-bit LSB executable, UCB RISC-V, RVC, soft-float ABI`; the same JSON plus `relocation-model: pic` and `position-independent-executables: true` links with `--pie` into `ELF32 … DYN (Position-Independent Executable file)`.
- **QEMU availability here.** `qemu-system-riscv32` and `qemu-system-riscv64` are not installed in this container. `apt-cache` shows `qemu-system-misc` 8.2.2 as the candidate and its `Provides` list names both riscv emulators; the install was only simulated.
- **Unverified (M0 settles each):** that `qemu-system-riscv32 -machine virt -cpu rv32` boots a `-kernel` ELF linked at `0x80200000` under its built-in OpenSBI, or needs `0x80400000` (QEMU aligns a raw 32-bit kernel image to 4 MiB; the ELF path may differ); that `a0`/`a1` carry hart id and FDT pointer as on rv64; that `/chosen/linux,initrd-start` is a 32-bit or 64-bit property here; that SBI legacy putchar, the TIME extension (deadline split over `a0`/`a1`) and `rdtime`/`rdtimeh` behave as expected; that the PLIC, UART0 and `timebase-frequency` match the rv64 `virt`; that `ebreak` is delegated and `c.ebreak` is 2 bytes; that a repo user app on this target relocates with `R_RISCV_RELATIVE` in a `DT_RELA` table (the probe produced no relocation at all, so the table type is not yet observed; the RISC-V psABI specifies RELA); that `STACK_WORDS` 8192 words (32 KiB on a 32-bit target) is enough; the ROM size on this target; which of the shared integration suites pass.

## Design

**Layout.**

```
arch/riscv/riscv32/        kernel binary: boot.S, trap.S, context_switching.S, cpu.rs, elf_arch.rs,
                           interrupts.rs, interrupt_controller.rs, virt.rs, main.rs, linker.ld, init.cfg,
                           rosx-riscv32.json, rosx-riscv32-user.json
arch/riscv/riscv-runner/   gains the RISCV32 runner static
usrlib/src/arch/riscv32.rs raw_syscall: the same norvc ebreak stub
```

`riscv32` depends on `input-protocol kernel riscv-generic system vfs-protocol`, exactly like `riscv64`; the row goes into `xtask/arch-rules.txt` in the commit that adds the crate.

**Copy first.** Every file above starts as a copy of its riscv64 twin and is edited for 32-bit widths. Duplicated Rust that is width-independent (`memory_blocks`, `window_at`, the trap-dispatch skeleton, `PlicController`) stays duplicated on purpose; `docs/todo/riscv-generic-extraction-after-riscv32.md` tracks the refactor once both ports pass their suites. Do not extract during this plan, even when the duplication is tempting.

**Shared crate.** `riscv-generic` changes only here: the `#[cfg(target_arch = "riscv64")]` gates on the CSR, SBI and `read_time` helpers widen to `any(target_arch = "riscv32", target_arch = "riscv64")`; `csr::read_time` and `sbi::set_timer` get a `target_pointer_width = "32"` variant (`timeh`/`time`/`timeh` retry loop for the read; the deadline's low word in `a0` and high word in `a1` for the call). These are register-width facts, not policy. The pure 64-bit-on-32 tick arithmetic (add a delta to a deadline held as two words, wrap, compare) is a small pure module in `riscv-generic` so it is host-unit-tested, because the `riscv32` binary crate has `test = false` like `riscv64`; the atomics that hold the state stay in the port.

**Time, per port.** `riscv32/src/interrupts.rs` holds the tick state in `AtomicU32` words only (`SYSTEM_TIME_MS` as high and low words read with a high-low-high retry, `NEXT_DEADLINE` as two words, `TIMEBASE_HZ` as one `u32`; a 10 MHz timebase fits). The tick is the SBI TIME call re-armed from the S-timer interrupt at 100 Hz, resyncing when a deadline falls behind, exactly as `docs/decisions/riscv-tick-is-the-sbi-timer.md` says. `Cpu::get_system_time` still returns `u64`. `scause` constants become `0x8000_0005` and `0x8000_0009`. No `AtomicU64` anywhere on this port; the style gate enforces it.

**Frames and assembly.** `boot.S`: `sw`, step 4. `swap_context`: 15 slots of 4 bytes (60 bytes: `ra`, `s0`–`s11`, `a0`, `a1`), `sw`/`lw`. `trap.S`: 32 slots of 4 bytes (128 bytes), `SEPC` and the saved `SPP` in the last two slots. `Cpu::initialize_stack` and the `TrapFrame` constants follow. Keep the register comments the assembly rules allow.

**ELF32 `RELA`.** The kernel loader's ELF32 path learns `DT_RELA`/`DT_RELASZ` (explicit addend, 12-byte entries) next to `DT_REL`, mirroring `apply_relocations64`, so it serves both i386 and RISC-V. The riscv32 `ElfArch::apply_relocation` handles `R_RISCV_RELATIVE` (3) by writing `base + addend` as a `u32` and `image_loaded` runs `fence.i`. This is a kernel-internal change, covered by unit tests that mirror the ELF64 `RELA` ones plus an ELF32 `REL` regression test; it goes through the `design-review` skill. No ABI or wire change.

**ISA and floor.** rv32imac, ABI `ilp32` (soft float), no `F`/`D`, atomics of at most 32 bits, no `AtomicU64`; the target JSON pins it. No ISA audit yet (`docs/decisions/riscv-has-no-isa-audit-yet.md` gets its revisit note).

**Boot data.** Same as riscv64: the FDT at `a1` is authoritative for RAM, reserved regions, the initrd window and `timebase-frequency`; `boot.S` parks every hart but 0. FDT cells stay 64-bit in the parser and are narrowed to `usize` in `main.rs`; the QEMU command uses `-m 256M`, so every address is below 4 GiB. If M0 shows a 32-bit-cell FDT, the parser's cell-width handling is checked in its host tests, not assumed.

**Runner and tooling.** `riscv-runner` gains `RISCV32` with `PlatformFacts { name: "riscv32", kernel_package: "riscv32", kernel_manifest: "arch/riscv/riscv32/Cargo.toml", kernel_target_spec: "arch/riscv/riscv32/rosx-riscv32.json", user_target_spec: "arch/riscv/riscv32/rosx-riscv32-user.json", kernel_dir_name: "rosx-riscv32", kernel_binary: "riscv32", user_dir_name: "rosx-riscv32-user" }` and the command `qemu-system-riscv32 -machine virt -cpu rv32 -smp 1 -m 256M -display none -chardev stdio,id=rosxcon,signal=off -serial chardev:rosxcon -kernel <elf> -initrd <rom> -no-reboot`; `supports` is false for both capabilities and `flow_support` is `{ boot_disk: false }`. Refactor the runner's shared body only if the copy would otherwise drift in an obvious way; the default is a second small `impl`. `xtask/src/arch.rs` picks the riscv roster by the runner's `boot_disk: false` fact or a shared predicate, not by a second name test; `HAZARD_ROOTS` gains `arch/riscv/riscv32/`; `.cargo/config.toml` gains `[target.rosx-riscv32-user]`; `tests-integration` and the release scripts gain the arch.

**Decisions that can wait** (records created in the plan PR, defaults named): `riscv32-is-rv32imac-on-virt`, `riscv32-copies-riscv64-before-extracting`, `riscv32-time-is-per-port-32-bit-atomics`.

## Milestones

### M0 — toolchain and machine preconditions (hard stop)
Nothing after M0 starts until every item here passes. If an item fails, stop and report; the maintainer decides whether to fix the toolchain, change the target or drop the plan.
- Reproduce the Today probe inside a scratch crate with the repo's real build flags: `core`, `alloc` and `compiler_builtins` build for `rosx-riscv32.json`; a kernel-shaped binary (linker script, `global_asm!`, `AtomicU32`) links; a PIE user-shaped binary built with the repo's `[target.*-user]` rustflags links. Record the exact JSONs in the impl file.
- Install `qemu-system-misc` (or the host's equivalent) and record `qemu-system-riscv32 --version` and the OpenSBI banner. If neither emulator can be installed, say so: integration milestones then have CI as their only evidence.
- Boot a throw-away `no_std` kernel on `qemu-system-riscv32 -machine virt -cpu rv32 -smp 1 -m 256M -kernel <elf> -initrd <file>` and record: the load address that works (`0x80200000` vs `0x80400000`), `a0`/`a1` at entry, the FDT's initrd property width and `timebase-frequency`, SBI legacy putchar output, a TIME-extension tick with a split deadline and a `timeh`/`time`/`timeh` read, `ebreak` trapping with `scause = 3` and `sepc` advancing by the instruction length, a UART interrupt through PLIC source 10 at S-context 1.
- Build one real repo user app for the riscv32 user target (a scratch target spec is enough) and record whether its relocations are `DT_RELA` or `DT_REL` and which relocation types occur.
- Pin the unchanged behaviour in unit tests that pass on today's code: an ELF32 image with only `DT_RELA` is not relocated by `apply_relocations32` today (the test the M2 change flips), and the existing `REL` path keeps its test.
Gate: `cargo xtask check`; `cargo test -p kernel -- --test-threads=1`; the probe and spike transcripts are in the impl file with every **Unverified:** claim above marked settled or turned into a stop.

### M1 — the `riscv32` kernel prints its banner
`arch/riscv/riscv32` as a 32-bit copy: target JSONs, `build.rs`, `linker.ld` at the address M0 found, `boot.S`, `main.rs` (`Platform` impl, `MemoryBlocks` from the FDT, SBI console, ROM validate), `virt.rs`, stubs for time. The widened `cfg` gates in `riscv-generic`. `RISCV32` in `riscv-runner` and the registry (tests updated: count, order, `find`). `arch-rules.txt` row, `HAZARD_ROOTS`, `.cargo/config.toml`, `xtask` usage text and roster selection, workspace member. `cargo xtask build riscv32` builds the kernel ELF and the ROM; the baseline and `unsafe` raise record land in this commit.
Gate: `cargo xtask check`; `cargo test -p riscv-generic -p riscv-runner -p runner-registry`; `cargo xtask build riscv32`; by hand `cargo xtask run riscv32` prints `[KERNEL] Initializing` and a `[ROM] addr=… size=… files=` line (skill `qemu-integration-debugging`).

### M2 — traps, 32-bit tick, ELF32 RELA, `init` and the shell
`trap.S`, `context_switching.S`, `cpu.rs`, `interrupts.rs` with the per-port 32-bit tick state, the pure tick arithmetic and its host tests in `riscv-generic`, `interrupt_controller.rs`, `elf_arch.rs`, `usrlib/src/arch/riscv32.rs`; the loader's `DT_RELA` support for ELF32 with its unit tests; the user build of the riscv roster; `kstatsd` and `init` launched; `uartd` input; the riscv32 `init.cfg` (a copy of riscv64's) and the ram root. The shell prompt appears and echoes typed input.
Gate: `cargo xtask check`; `cargo test -p kernel -- --test-threads=1`; `cargo test -p riscv-generic`; `cargo xtask build riscv32`; by hand the boot log shows the `[INIT]` plan, the prompt, no `[IRQGUARD]`, no panic, and a silent stack-watermark tripwire.

### M3 — harness, integration parity and CI
`tests-integration`: `riscv32` in the arch list and its tests, the UART console for the arch, the per-arch match arms in `mmio_probe.rs`, `boot_and_exit_status.rs` and `rom_release.rs` (measure the riscv32 ROM-size constant from a real run, do not copy `255650`), and a classification of every test file under `tests-integration/tests/` as runs, skipped with a stated reason, or fails with a todo. Measure peak memory during unpack and the watermark for `STACK_WORDS`. CI: build and integration jobs for riscv32, and the release package (`.github/package-riscv32.sh`, `riscv32-run.sh`, tarball), noting the existing `docs/todo/release-run-sh-drifts-from-the-riscv-runner.md`.
Gate: `cargo xtask check`; `ROSX_ARCH=riscv32 ROSX_KERNEL_ELF=<absolute path to the release kernel> cargo test -p tests-integration -- --test-threads=1` green for every file marked "runs"; the same suite on `riscv64` and `x86_64` unchanged.

### M4 — docs and records
`docs/architecture/riscv32-virt.md` with its invariants and the 32-bit differences (time, frames, RELA, load address, no 64-bit atomics); the invariant line in `AGENTS.md` and the README table, as a proposal that lands after approval in its own commit; `docs/architecture/riscv64-virt.md` cross-link; revisit notes on `riscv-has-no-isa-audit-yet`, `riscv-single-hart-no-smp` and `riscv-tick-is-the-sbi-timer`; the `retro` report.
Gate: `cargo xtask check`.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill on the final head, covering x86_64, x86_32, riscv64 and riscv32 where `verify` reaches them; record the verdict lines in the impl file. State plainly that no claim is made about real RISC-V hardware.

## Out of scope

- A network and a block device on riscv32: `docs/todo/riscv-networking.md` and `docs/todo/riscv-virtio-blk-provider.md` cover both riscv ports and get a line saying so.
- Extracting the duplicated code into `riscv-generic`, a shared `Monotonic` time type and a shared runner body: `docs/todo/riscv-generic-extraction-after-riscv32.md`.
- More than one hart (`docs/todo/riscv-smp.md`), a second platform (`docs/todo/riscv-sifive-u-runner.md`), a lower ISA floor than rv32imac or a riscv `check-isa` audit (`docs/decisions/riscv-has-no-isa-audit-yet.md`), an MMU or U-mode, and real-hardware boot.
