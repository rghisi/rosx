# RISC-V 64 port on QEMU `virt` — S-mode under OpenSBI, ramfs root, UART console, no block driver

> **Status:** planned (2026-12-19). Written against `main@d68d2c3`. Nothing in this plan is built yet.
> **Superseded in part (2026-12-20):** the `MmioAcquire`/`MmioRelease` ABI below (and its `ERROR_BIT` ceiling) is replaced by the unified `IoAcquire`/`IoRelease` pair of `plans/unified-io-windows.md`; the syscall numbers 45/46 quoted here are stale (the shipped numbers are 46/47).
> **Origin:** the maintainer asked for a feasibility check of a `riscv64` port with QEMU as the reference platform (2026-12-17), then chose the `virt` machine, a ramfs root instead of a block device (PR #230, merged) and a new MMIO syscall pair (2026-12-19). `AGENTS.md` lists RISC-V as a future port; `arch/` is already organised per family and `arch/runner-core` / `arch/runner-registry` exist for a second platform.
> **Evidence base:** `kernel/src/platform/{cpu,elf,platform,portio,interrupt,bootinfo,output}.rs`, `kernel/src/port_authority.rs`, `kernel/src/syscall/{mod,hosts,port}.rs`, `system/src/{syscall_numbers,error,irq,boot_plan,boot_disk}.rs`, `arch/x86/x86_64/src/*`, `arch/runner-core/src/lib.rs`, `arch/runner-registry/src/lib.rs`, `xtask/src/{arch,main,boot_disk}.rs`, `tests-integration/src/qemu.rs`, `plans/harness-console-channels.md`, `docs/todo/{boot-disk-builder-is-x86-specific,runner-direct-kernel-and-capabilities}.md`, `docs/decisions/{rom-map-assumes-flat-address-space,runner-crates-stay-directly-under-arch}.md`, and four throw-away spikes on QEMU 8.2.2 / OpenSBI v1.3 (results under Today).
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the architecture doc of each subsystem you touch first.

## Goal

A. A `riscv64` port boots on `qemu-system-riscv64 -machine virt` under OpenSBI: the kernel runs in S-mode, loads `init` from the `-initrd` ROM, mounts a ramfs on `/`, unpacks the app set from the ROM and reaches the shell prompt over the UART. No block device driver exists on this port.

B. The platform seams the port needs land first and prove themselves on x86: a boot-medium seam in `arch/runner-core` (direct-kernel boot), a capability notion for device-specific tests, an `ElfArch` instruction-cache hook, and the `MmioAcquire` / `MmioRelease` syscalls with their kernel authority.

C. The integration harness drives the port through the UART (the injector specified in `plans/harness-console-channels.md` Design 3.5), and the shared suites (boot, shell, ctrl-c, ps, background jobs, kstats, ROM release) run on `riscv64` in CI.

What does not change: the `Mount` wire format, the `Cpu`/`PortIo`/`InterruptController` traits, the IPC and future wire, `system::boot_info`, the 486 floor, the x86 boot chain and the shipped x86 boot plans. Maintainer approvals recorded for this plan (2026-12-19): the syscalls `MmioAcquire` (45) and `MmioRelease` (46) with their error codes in `system`, and the constant `SOURCE_NAME_UART` in `protocol/input`. Every other `system` or `protocol/*` change stops and asks.

**Prerequisite, outside this plan:** `plans/harness-console-channels.md` (the `OutputChannel` and `KeyInjector` seams in `tests-integration`) is executed first, as its own PR. M0 checks that it has landed. This plan builds the UART injector as that plan's first production caller.

## Today

Verified on this tree (2026-12-19) unless marked **Unverified:**

- **Portable kernel.** `kernel/` is `no_std`, depends only on `system`, and reaches hardware through `Cpu`, `ElfArch`, `PortIo` (`kernel/src/platform/`) and the `InterruptController` trait (`platform/interrupt.rs`). `Platform` (`platform/platform.rs`) bundles `Cpu`, `ElfArch`, `PortIo`, `Algorithm` and `PORT_POOL`.
- **Flat address space, one privilege level.** x86 runs every task in ring 0; the "syscall" is a trap into the kernel (`arch/x86/x86_64/src/syscall.S`); user ELFs are PIE images relocated by `ElfArch::apply_relocation` (one RELATIVE type per arch). `kernel/src/elf/mod.rs` does not check `e_machine` (only its tests set it).
- **Boot data.** The x86 arch `main.rs` gets a `BootInfo` from the stage chain and builds `MemoryBlocks` (`kernel/src/memory/mod.rs`: 32 blocks max, `BlockUse::Free|Held`; the initrd is a `Held` block released by `init`). `kernel::rom::validate` / `init` / `program` take the initrd slice.
- **Boot plan.** The plan is built in the arch `main.rs` with `BootPlan` (`system::boot_plan`). `init` runs `service`, `run`, `handoff`, `conf <path|rom:name>`, `mkdir` and `copy rom:<name> <path>` (PR #230). `vfsd` mounts a ramfs when asked for the device `ram`. `xtask` writes `unpack.recipe` into a ROM whose roster exceeds `BOOTSTRAP_APPS`; no shipped roster does today.
- **Ports.** `PortAuthority` (`kernel/src/port_authority.rs`) holds an 8-entry grant table of `u16` ranges, bounded by `Platform::PORT_POOL`, exclusive across tasks, revoked at task termination through `ForRevokingPortGrants`. Syscalls 33–36, 38, 39. The last number in use is 44 (`RomRelease`); 45 and 46 are free.
- **IRQs.** `system::irq` allows subscription to IRQ 3–7 and 9–15 (`MAX_IRQ = 15`, names `IRQ0` to `IRQ15`); `kernel/src/platform/interrupt.rs` dispatches 16 lines; level-triggered lines stay masked until `IrqClear`.
- **Runner.** `PlatformFacts` / `PlatformRunner` / `SessionSpec { mode, boot_disk: PathBuf, data_disks, nic }` (`arch/runner-core`), `runner_registry::RUNNERS = [X86_64, X86_32]`. `boot_disk`, `prepare_medium` and `fat_disk` still name `x86_runner` (`docs/todo/boot-disk-builder-is-x86-specific.md`).
- **Harness.** `QemuSession` reads guest output from `-debugcon stdio` and injects keys with the monitor's `sendkey` (PS/2). It has no UART path.
- **Toolchain.** Rust nightly 2026-10-03 with `rust-src`; custom target JSONs build with `-Zbuild-std=core,alloc,compiler_builtins -Zbuild-std-features=compiler-builtins-mem -Zjson-target-spec`. `riscv64*-unknown-none-elf` are also installable, but the repo's pattern is a custom JSON per arch.

Spike results (QEMU 8.2.2, OpenSBI v1.3, SBI runtime 1.0, `-machine virt -cpu rv64 -smp 1 -m 128M`, default firmware, `-kernel` ELF linked at `0x80200000`):

- The kernel enters in S-mode at `0x80200000` with `a0` = hart id and `a1` = FDT pointer (`0x87e00000` at 128 MiB). `sstatus.SIE` is 0 at entry. The boot hart ISA string includes `time,sstc`.
- `medeleg` is `0xf0b509`: bit 3 (breakpoint) is delegated, so `ebreak` in S-mode traps to `stvec` with `scause = 3`. The assembler emits the 2-byte `c.ebreak` when the C extension is on; a `.option norvc` `ebreak` is 4 bytes. `sepc` must advance by the length read from the instruction.
- `-initrd <file>` appears in the FDT as `/chosen/linux,initrd-start` and `linux,initrd-end` (64-bit properties here).
- `ecall` with `a7 = 0x54494D45` (SBI TIME, `a6 = 0`, `a0` = absolute `time` value) re-arms the timer; `rdtime` is readable in S-mode; the timer is 10 MHz; 29 ticks arrived in the spike's run. `sie.STIE` is bit 5.
- With `IER = 1` on the 16550 at `0x10000000`, PLIC priority for source 10 set, the enable word at `0x0c002080` (S-mode context 1 of hart 0) set, threshold at `0x0c201000` set to 0 and `sie.SEIE` (bit 9) on, a received byte raised an external interrupt: claim at `0x0c201004` returned 10 and the byte read from `0x10000000`.
- SBI legacy console putchar (`a7 = 1`) works; the runtime SBI version is 1.0, so there is no Debug Console extension.
- A PIE built from a custom target JSON (`relocation-model: pic`, `position-independent-executables`, linker args `-pie --no-dynamic-linker`) holds only `R_RISCV_RELATIVE` (type 3) relocations, code addresses at 0.
- **Unverified:** each spike was throw-away; M3, M4 and M5 re-prove the same facts inside the repo's crates. **Unverified:** behaviour with `-m` other than 128M and with `-smp > 1`. **Unverified:** that OpenSBI's own use of the UART (the SBI console) coexists with `uartd` reading `RBR` under load; M6 measures it. **Unverified:** that the stack depths measured on x86 (`STACK_WORDS` 8192 on x86_64) suffice on RV64; M5 and M7 read the watermark tripwire. **Unverified:** which of the 38 files under `tests-integration/tests/` pass on `riscv64`; M7 produces the table.

## Design

**Layout** (`arch/` rule in `AGENTS.md`: one directory per family, a `<family>-generic` shared crate, family-agnostic crates directly under `arch/`):

```
arch/riscv/riscv-generic/   width-independent, no_std: fdt.rs, sbi.rs, plic.rs, csr.rs, ansi_input.rs
arch/riscv/riscv64/         kernel binary: boot.S, trap.S, context_switching.S, cpu.rs, elf_arch.rs,
                            interrupts.rs, mmio.rs, virt.rs, main.rs, linker.ld,
                            rosx-riscv64.json, rosx-riscv64-user.json, .cargo/config.toml
arch/riscv/riscv-runner/    PlatformRunner for QEMU virt (RISCV64 static)
apps/uartd/                 UART RX daemon, an inputd source
usrlib/src/arch/riscv64.rs  raw_syscall (norvc ebreak), MMIO window wrapper in usrlib/src/mmio.rs
```

`arch/runner-core` and `arch/runner-registry` stay directly under `arch/` (`docs/decisions/runner-crates-stay-directly-under-arch.md`); the registry gains `&riscv_runner::RISCV64`, and that decision gets its revisit note at M3.

**Privilege model.** The kernel and every task run in S-mode, one hart, no MMU (`satp = 0`), no U-mode, mirroring x86's flat ring-0 model. OpenSBI owns M-mode. The syscall is `ebreak`: number in `a7`, arguments in `a0..a2`, result in `a0`. The user stub is `.option push; .option norvc; ebreak; .option pop` so the instruction is 4 bytes; the trap handler still derives the length from the instruction at `sepc` and advances `sepc` by it, because kernel and runtime code can contain `c.ebreak`. Trap entry leaves `sstatus.SIE = 0`; the exit path sets `sstatus.SPIE = 1` before `sret`, which gives the existing contract "IF=0 from entry, IF=1 only at user return". A task's first dispatch enters with SIE = 0, like x86. `Cpu::enable_interrupts` / `disable_interrupts` / `are_interrupts_enabled` read and write `sstatus.SIE`; their call sites stay inside `xtask/irq-mask-allowlist.txt` (add the riscv files, not new kernel call sites). `Cpu::halt` is `wfi`. `swap_context` saves the callee-saved registers on the task stack and begins with SIE cleared, like the x86 pair.

**FP and ISA.** `rv64imac`, ABI `lp64` (soft float), no `F`/`D`: no FP state to save, matching the x86 no-FP stance. The kernel target JSON (rv64, code-model `medium`, `max-atomic-width` 64, `+m,+a,+c`, linker `rust-lld`, `panic-strategy: abort`) links at `0x80200000` with `kernel_phys_end` exported. The user target JSON adds `relocation-model: pic`, `position-independent-executables` and the PIE link arguments; `usrlib`'s user linker script follows the x86 one (`xtask` and the `.cargo/config.toml` carry the arguments; never export `RUSTFLAGS`).

**Boot data.** `riscv-generic::fdt` is a bounds-checked parser over a `&[u8]` the caller validated; it yields the RAM ranges, the reserved ranges (`/memreserve/` and `/reserved-memory`), the initrd range, `timebase-frequency` and the `/soc` device list needed to cross-check `virt.rs`. The arch `main.rs` builds `MemoryBlocks`: free from `kernel_phys_end` to the top of RAM minus the reserved ranges, the FDT blob and the initrd; the initrd is a `Held` block. No `system::boot_info` change: the handoff is the FDT, not `BootInfo`. `virt.rs` holds the board's fixed addresses (UART0 `0x10000000`, PLIC `0x0c000000`) and names the IRQ numbers; **the FDT is authoritative for RAM and the initrd, `virt.rs` for device addresses until a second board exists**.

**Timer and IRQs.** The tick is the SBI TIME call re-armed from the S-timer interrupt at 100 Hz (`TICK_RATE_HZ`, as on x86); `SYSTEM_TIME_MS` advances 10 ms per tick; the waitable timer (PR #228) keeps its tick granularity. `riscv-generic::plic` implements `InterruptController` for S-mode context 1 of hart 0 (priority, enable, threshold, claim, complete); the IRQ numbers are the PLIC source numbers (UART0 is 10, inside `system::irq`'s subscribable range). A level-triggered source stays masked until `IrqClear`; the timer is an edge-style registration with no unmask step.

**Console.** Kernel output (`KernelOutput`) is the SBI legacy putchar. The UART transmit path is therefore OpenSBI's, and `uartd` never writes the transmit register. `uartd` only programs `IER`, reads `LSR`/`RBR` and acknowledges the PLIC through `IrqClear`.

**MMIO capability (new ABI, approved).** `MmioAcquire(base, len)` (45) and `MmioRelease(base, len)` (46). A platform declares `Platform::MMIO_POOL: &'static [MmioRange]` (empty on both x86 ports, so the call answers `MmioRangeNotInPool` there); the kernel validates the range once against the pool, grants it exclusively across tasks (`MmioRangeBusy`), idempotently for the holder, with a bounded table (`MmioGrantTableFull`), and revokes it at task termination on both `Exit` and `Kill`. Success returns the window's user-visible base address, which is the physical address while the address space is flat (`docs/decisions/rom-map-assumes-flat-address-space.md` gets a sentence; a new decision `mmio-grant-returns-the-physical-address` records the revisit trigger). The authority is a new `kernel/src/mmio_authority.rs` that mirrors `PortAuthority` for `usize` ranges, held by the task lifecycle behind a new driven port `ForRevokingMmioGrants`; `decode` stays pure, the new `kernel()` calls live in a `hosts.rs` struct, and `handle_syscall` only routes (`docs/architecture/syscall-edge.md`). The new `ErrorCode`s sit in the `0x05xx` band next to the port codes; pick the next free values from `system/src/error.rs`. `usrlib::mmio::MmioWindow` is the safe wrapper (`read8/16/32`, `write8/16/32`, bounds-checked against the acquired window; the volatile accesses are its only `unsafe`), released on drop. Size budget: two request frames use the existing three-argument syscall registers; no IPC payload changes.

**Input path.** `uartd` acquires the UART window, enables the receive interrupt, subscribes to `IRQ10`, drains the receive FIFO on each event, calls `IrqClear`, turns bytes into the existing input chars with `riscv-generic::ansi_input` (CR and LF → `\n`, `0x08` and `0x7f` → backspace, `ESC [ A..D` → `KEY_ARROW_*`, a lone `ESC` after a timeout → `KEY_ESCAPE`, Ctrl+letter pass-through so `CONTROL_C` works) and pushes them to `inputd` under the new source name `SOURCE_NAME_UART` (`protocol/input/src/wire.rs`, approved). The lone-escape timeout uses the waitable timer; its value is **Unverified** and measured at M6. The decoder is pure and unit-tested on the host (`ansi_input` lives in `riscv-generic` so `uartd` and the harness agree on the encoding).

**ELF loading.** `ElfArch` gains `fn image_loaded(&self, base: usize, len: usize)`, called once by the loader after relocation; x86 implements it as a no-op, riscv as `fence.i`. This is a kernel-internal trait change with an x86 caller path that exists today (the loader), so it is not test-only surface.

**Runner and boot medium.** `SessionSpec.boot_disk` becomes `boot: BootMedium` with `Disk(PathBuf)` (x86, unchanged commands) and `Kernel { elf, initrd }` (riscv: `-kernel`, `-initrd`, default firmware). `PlatformRunner` gains `supports(&self, Capability) -> bool` with `Capability::{Ata, Ne2k, PartitionedDisk, ...}` as the first callers need them; a platform answers `UnsupportedRequest` naming a disk or NIC it lacks. The boot-disk builder moves behind the runner so `xtask` and the harness stop naming `x86_runner` (the two todos above are deleted in the commit that completes them). `riscv-runner` builds: `-machine virt -cpu rv64 -smp 1 -m 256M -display none -monitor … -chardev stdio,id=rosxcon,signal=off -serial chardev:rosxcon -kernel <elf> -initrd <rom> -no-reboot` (exact flags confirmed at M3 against `plans/harness-console-channels.md` Design 3.5; not `-nographic`, so the monitor stays a separate socket and Ctrl+A / Ctrl+C stay bytes).

**Ram root.** The riscv boot plan is `service rom:vfsd`, `service rom:inputd`, `service rom:uartd <SOURCE_NAME_UART>`, `run rom:mount ram /`, `conf rom:unpack.recipe`, `handoff /bin/shell`, `handoff rom:shell`. `ArchSpec.rom_apps` becomes a per-arch roster: the riscv one is the bootstrap set minus `atad`, `blockd`, `attach` and `ps2d`, plus the apps that run without a block or PS/2 device (the shell, `init`, the `system::boot_disk` apps that need only IPC/VFS/timers); `xtask` writes `unpack.recipe` for it through the existing roster rule. Apps for devices the port lacks (`atad`, `ata`, `ne2kd`, `ne2k`, `pcid`, `pci`, `arp`, `ipd`, `ip`, `ps2d`, `blockd`, `attach`, `format`) are left out of the riscv ROM. The unpack runs while the ROM and the ramfs copy coexist; on riscv at 256 MiB the cost is tolerable and M7 measures it.

**Gates and baselines.** New crates get arrows in `xtask/arch-rules.txt` mirroring `rosx` / `x86-generic`; the `unsafe` baseline rises per crate with a record in `docs/decisions/` and the plan's impl file (skill `record-unsafe-or-baseline-raise`); no comments except the allowed short `unsafe` doc comment that links its `docs/rationale/` page; `#[allow]` is banned. `check-isa` is x86_32-only today: riscv gets no ISA audit in this plan (**decision:** `docs/decisions/riscv-has-no-isa-audit-yet.md`, revisit when a riscv baseline other than `rv64imac` is wanted).

**Decisions that can wait** (each a `docs/decisions/` record with the default named; created in the plan PR): `riscv-s-mode-under-opensbi`, `riscv-console-output-is-sbi-legacy-putchar`, `riscv-tick-is-the-sbi-timer`, `mmio-grant-returns-the-physical-address`, `riscv-single-hart-no-smp`, `riscv-has-no-isa-audit-yet`.

## Milestones

### M0 — pin the behaviour
Characterisation tests that pass on the unchanged code and settle the prerequisites:
- `plans/harness-console-channels.md` has been executed: `tests-integration` has `OutputChannel` and `KeyInjector`. If not, stop and report; this plan does not start without it.
- Pin today's x86 `PortAuthority` behaviour (acquire, busy, not-in-pool, idempotent, revoke at termination) so M2's authority can reuse the shape; pin the x86 runner command lines for `X86_64` and `X86_32` (existing `x86_runner` tests); pin that `kernel/src/elf` accepts a RISC-V `e_machine` (a unit test with `e_machine: 0xF3`).
- Re-run the four spikes of Today inside a scratch crate and record the numbers in the impl file (entry registers, `medeleg`, initrd properties, tick count, UART IRQ).
Gate: `cargo xtask check`; `cargo test -p kernel -- --test-threads=1`; the spike transcript in the impl file.

### M1 — runner boot-medium seam and capabilities (x86 only)
`arch/runner-core`: `BootMedium`, `Capability`, `supports`; `x86-runner` and the registry follow; `xtask` and the harness stop naming `x86_runner` (the builder moves behind the runner); delete the two todo files this completes. No behaviour change on x86.
Gate: `cargo xtask check`; `cargo xtask test` (x86_64) green; the x86 runner command-line tests unchanged.

### M2 — `MmioAcquire` / `MmioRelease` and `ElfArch::image_loaded`
`system`: syscall numbers 45 and 46 and the new error codes with round-trip tests; kernel: `Platform::MMIO_POOL`, `kernel/src/mmio_authority.rs`, the lifecycle revoke port, the syscall decode and host struct, unit tests for every outcome (grant, busy, not in pool, table full, idempotent, revoke on `Exit` and on `Kill`); `usrlib`: `Syscall::mmio_acquire/mmio_release` and `MmioWindow`; `ElfArch::image_loaded` with x86 no-ops and the loader call; update `docs/architecture/syscall-edge.md` and the architecture doc that lists the syscalls. x86 ports declare an empty pool.
Gate: `cargo xtask check`; `cargo test -p kernel -- --test-threads=1`; `cargo test -p system -p usrlib`; one x86_64 integration case proves `MmioAcquire` answers not-in-pool.

### M3 — `riscv-generic` and the runner
`arch/riscv/riscv-generic` with `fdt`, `sbi`, `csr`, `plic` and `ansi_input`, host-unit-tested (the FDT parser against a `qemu-system-riscv64 -machine virt,dumpdtb=…` fixture committed under the crate's tests and against truncated and malicious blobs); `arch/riscv/riscv-runner`; registry entry and tests; `arch-rules.txt` arrows; baselines and decision records for the new `unsafe`.
Gate: `cargo xtask check`; `cargo test -p riscv-generic -p riscv-runner -p runner-registry`.

### M4 — the `riscv64` kernel prints its banner
`arch/riscv/riscv64`: target JSON, linker script, `boot.S` (park non-boot harts, set `sp`, `stvec`, clear `.bss`), `main.rs` with the `Platform` impl and `MemoryBlocks` from the FDT, SBI console output, `virt.rs`. Boots to `[KERNEL] Initializing`, the memory map line and the ROM validate line, then halts. `cargo xtask build riscv64` builds the kernel ELF and the ROM; `cargo xtask run riscv64` boots it.
Gate: `cargo xtask check`; `cargo xtask build riscv64`; by hand: `cargo xtask run riscv64` prints a `[ROM] addr=… size=… files=` line (the skill `qemu-integration-debugging` for flags).

### M5 — traps, tick, context switch, syscalls, `init`
`trap.S`, `context_switching.S`, `cpu.rs` (`initialize_stack`, `swap_context`, interrupt flag, `halt`), `interrupts.rs` (trap dispatch, SBI timer tick, PLIC dispatch to `kernel::platform::interrupt::dispatch_irq`), `elf_arch.rs`, the `usrlib` riscv stub, `kstatsd` and `init` launched; the user target builds the ROM apps. The `init` boot plan runs until the shell is the only missing piece (`[INIT] boot plan` lines, `kstatsd`).
Gate: `cargo xtask check`; `cargo xtask build riscv64`; by hand: the boot log shows the `[INIT] boot plan of` line and no `[IRQGUARD]` and no kernel panic; the stack watermark tripwire is silent.

### M6 — `uartd`, the UART injector and the shell prompt
`apps/uartd`, `SOURCE_NAME_UART`, the riscv boot plan up to `handoff`, the UART `OutputChannel`/`KeyInjector` implementation with its `cat`-backed wiring test (as `plans/harness-console-channels.md` Design 3.5 and 3.6 specify, including a round-trip test of the injector encodings against `ansi_input`), `QemuSession::spawn` for `riscv64` through the runner. The shell prompt appears and echoes typed input; arrows, backspace and Ctrl+C behave as on x86.
Gate: `cargo xtask check`; `ROSX_ARCH=riscv64 cargo test -p tests-integration --test boot_and_exit_status -- --test-threads=1` against the prebuilt kernel; the lone-escape timeout value and its evidence in the impl file.

### M7 — ram root and the shared suites
The riscv `rom_apps` roster, the ram-root boot plan, `Capability` guards on the device-specific test files (skip with a stated reason), and the classification table of all files under `tests-integration/tests/` (runs, skipped with reason, fails with a todo). Measure peak memory during unpack and the `STACK_WORDS` for riscv.
Gate: `ROSX_ARCH=riscv64 cargo xtask test` green for every file marked "runs"; `cargo xtask test` (x86_64) green.

### M8 — CI and docs
`.github/workflows/ci.yml` and `build-artifacts.yml` build and test `riscv64` (install `qemu-system-misc`); `AGENTS.md`, `README.md`, `docs/architecture/boot-media-and-harness.md`, a new `docs/architecture/riscv64-virt.md` with its invariants (S-mode, flat address space, `ebreak` syscall, SBI console, MMIO grants), and the `docs/todo/` files for the out-of-scope work.
Gate: `cargo xtask check`; the CI recipe for riscv64 runs locally.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill on the final head, covering x86_64, x86_32 and `riscv64`; record the verdict lines in the impl file. State plainly that no claim is made about real RISC-V hardware.

## Out of scope

Each gets a `docs/todo/` file created in this plan PR, with a trigger:
- `riscv-virtio-blk-provider.md` — a virtio-mmio block provider for `blockd` (a disk root on riscv).
- `riscv-networking.md` — virtio-net or a PCI NIC on `virt`.
- `riscv-sifive-u-runner.md` — the second reference platform (`sifive_u`, SPI SD, SiFive UART), when real-board fidelity matters.
- `riscv-smp.md` — more than one hart, with `docs/decisions/smp-lock-primitive-deferred.md`.
- Also unbuilt and not tracked as todos: an MMU or U-mode (revisit via `rom-map-assumes-flat-address-space.md`), the SBI Debug Console, real-hardware boot, a riscv `check-isa` audit.
