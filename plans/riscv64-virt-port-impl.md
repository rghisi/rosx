# RISC-V 64 port on QEMU virt — implementation evidence log

Parent document: `plans/riscv64-virt-port.md`. Base: `main@d68d2c3`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- **Spike host differs from the plan's "Today" spikes.** The plan's four spikes ran on QEMU 8.2.2 / OpenSBI v1.3 / SBI runtime 1.0. This M0 re-proves every one of them on **QEMU 10.2.1 / OpenSBI v1.8 / SBI runtime 3.0** (`-machine virt -cpu rv64 -smp 1 -m 128M`, default firmware, `-kernel` ELF linked at `0x80200000`, a 64-byte `-initrd`). All facts hold; the deviations below are recorded.
- **`medeleg` is `0xf4b509` here, not `0xf0b509`.** OpenSBI v1.8 prints `MEDELEG = 0xf4b509`, `MIDELEG = 0x1666`. Bit 3 (breakpoint) is delegated in both the plan's value and this one, so the conclusion (S-mode `ebreak` traps to `stvec` with `scause = 3`) is unchanged. `medeleg` is an M-mode CSR and cannot be read from S-mode, so delegation is proven **functionally** (the `ebreak` trap arrives at `stvec`), not by reading the CSR.
- **`sbi_get_version` (BASE, FID 0) returns `0` on SBI runtime 3.0**, where the plan's SBI 1.0 returned a packed version. The DBCN probe (EID `0x44434E43`, FID 0) returns `-2` (`SBI_NOT_SUPPORTED`) even though OpenSBI's banner lists `dbcn`. Console output stays the SBI **legacy putchar** (EID `0x01`, FID 0), exactly as decision `riscv-console-output-is-sbi-legacy-putchar` already names; the version/DBCN anomalies do not change that.
- **M0 adds one test, not three pins.** The plan asks to pin `PortAuthority`, the x86 runner command lines and RISC-V `e_machine` acceptance. The first two are already pinned by existing tests (recorded under M0, not duplicated); only the `e_machine` pin is new code.
- **The runtime FDT carries OpenSBI's own nodes.** The FDT OpenSBI passes at `a1` has `reserved-memory` / `mmode_resv0@80040000` / `mmode_resv1@80000000` that a bare `qemu-system-riscv64 -machine virt,dumpdtb` fixture lacks. M3's bounds-checked parser must treat these as reserved ranges (it already plans to read `/reserved-memory` and `/memreserve/`), and M3's `dumpdtb` fixture should be captured from a real `-kernel` boot or supplemented, so the fixture matches what the kernel actually sees.
- **`timebase-frequency` lives under `/cpus`, not at the root**, in both the runtime FDT and the `dumpdtb` fixture (value `10000000`). M3's parser must look for it under `/cpus`.
- **M1 lands the contract, not just x86 behaviour.** `BootMedium::Kernel` and the capability refusals have no RISC-V producer until M3/M4; the plan's M1 names `BootMedium`, `Capability` and `supports` as runner-core deliverables ("x86 only" scopes the *behaviour change*, and the pinned x86 command vectors must not move). `kernel`-side code that keeps these true: `X86Runner::qemu_command` refuses `BootMedium::Kernel` by name; `supports` gates the data-disk (`Ata`) and NIC (`Ne2k`) attaches so the trait method has a production caller today.
- **M1 exposes the chain kit through the registry, and moves launch resolution behind the trait.** `docs/todo/boot-disk-builder-is-x86-specific.md` offered two routes; M1 takes both halves that fit: the launch coupling (`prepare_medium`, `interactive_data_disks`) becomes `PlatformRunner` methods (`resolve_boot_medium`, `interactive_data_disks`), and the builder kit (`chain`) stays in `x86-runner` but is re-exported by `runner-registry` ("an x86-only crate the registry hides"), so `xtask` and `tests-integration` drop the `x86-runner` dependency entirely. A `prepare_boot_disk` *method* is deferred to M4, whose riscv build flow is its first caller (it decides whether a platform's build creates a boot disk at all); moving the volume-fill orchestration into the runner before that caller exists would move xtask policy (app roster, ROM, ISA audits) into the runner crate with no proof of shape.
- **M1 adds `Capability::Ata` and `Capability::Ne2k` only.** The plan says variants land "as the first callers need them"; the M1 callers are the two `qemu_command` guards. `PartitionedDisk` and the test-file skip guards are M7 (the plan puts them there).
- **Invariants that apply to M1** (design-review): dependencies point down only — `xtask` and `tests-integration` lose the `x86-runner` arrow (`xtask/arch-rules.txt` in the same commit); the trait stays small (three added methods, all with x86 impls); one route decides the boot medium (`PlatformRunner::resolve_boot_medium` is the only resolver; `SessionSpec.boot` carries the result); no behaviour change on x86 — the pinned command vectors in `x86-runner`'s tests are the proof, and they stay unmodified except for the `SessionSpec` field rename in the test helper; doc claims updated in the same commit — `docs/architecture/boot-media-and-harness.md`'s "residual x86 coupling" paragraph.
- **M2: the syscall numbers shift to 46 and 47.** The plan pre-approved `MmioAcquire` (45) and `MmioRelease` (46) against `main@d68d2c3`, where 44 (`RomRelease`) was the last number in use. PR #234 — merged into this branch as the plan's own prerequisite — took 45 for `FutureCancel`. The maintainer approved the shift on 2026-12-19: **`MmioAcquire = 46`, `MmioRelease = 47`**; the approval's intent (the syscall pair, their error codes in the `0x05xx` band) is unchanged.
- **M2: the integration probe is a new `mmio` app.** The M2 gate needs one x86_64 integration case proving `MmioAcquire` answers not-in-pool; no existing app is a syscall probe and every host candidate is domain-bound. The maintainer approved on 2026-12-19 a new `apps/mmio` probe with one row in `system::boot_disk::APP_DIRECTORIES` (`Directory::Tests`) — a `system` treaty change outside the plan's pre-approval list, approved explicitly. The probe is reusable by the riscv milestones (M6/M7) for MMIO proofs.
- **M2 error codes** take the next free `0x05xx` values after the port band: `MmioAccessDenied = 0x0506`, `MmioRequestInvalid = 0x0507`, `MmioRangeNotInPool = 0x0508`, `MmioRangeBusy = 0x0509`, `MmioGrantTableFull = 0x050A` — the port codes' five outcomes, one band over.
- **M2 invariants that apply** (design-review): the MMIO authority mirrors `PortAuthority` exactly (pool validated once kernel-side, exclusive across tasks, idempotent for the holder, bounded table, revoked at termination on both `Exit` and `Kill`); `handle_syscall` only routes and `decode` stays pure (the new `Mmio` domain file follows `port.rs`); the caller task resolves inside the production host, never in a request (`syscall-edge.md`); `MmioWindow`'s volatile accesses are the only `unsafe` the milestone adds (usrlib), recorded per `record-unsafe-or-baseline-raise`; the decision `mmio-grant-returns-the-physical-address` already names `usrlib::mmio::MmioWindow` as the only dereferencer.
- **M3: layout and dependencies** (design-review). `arch/riscv/riscv-generic` follows the family rule (AGENTS.md): family directory, `<family>-generic` shared crate. It must not depend on `kernel` — its `ansi_input` is consumed by `apps/uartd` (user space, M6) and by the harness, so its only dependencies are `input-protocol` (the existing `KEY_*` constants, so the decoder and the shell cannot drift) and `volatile` (the MMIO crate `x86-generic` already uses; not a new third-party dependency). Arrows land in `xtask/arch-rules.txt` in the same commit (`check-arch` compares cargo metadata against it).
- **M3: `unsafe` policy for the new crates.** `sbi` (`ecall`), `csr` (`csrr`/`csrs`) and `plic` (the physical-base pointer cast and its two register helpers) carry the milestone's `unsafe`; the asm ones are gated `#[cfg(target_arch = "riscv64")]` so the host unit-test build compiles the pure parts. Every `unsafe` item gets a doc comment linking the new rationale `docs/rationale/riscv-machine-seams.md`, the two new crates get their first `style-baseline.txt` entries and one decision record covers the rise (`record-unsafe-or-baseline-raise`). The PLIC host tests build the struct over a heap register image in-module, so no test-only constructor enters the production surface.
- **M3: the FDT is not trusted.** `riscv-generic::fdt` is a bounds-checked parser: every offset, length and string is validated against the blob before use; truncated and malicious blobs are rejected, never panic. The fixture is a real `qemu-system-riscv64 -machine virt,dumpdtb=…` output committed under the crate's `tests/`.
- **M3: runner flags are the pinned vector.** `riscv-runner`'s command is exactly `-machine virt -cpu rv64 -smp 1 -m 256M -display none -chardev stdio,id=rosxcon,signal=off -serial chardev:rosxcon -kernel <elf> -initrd <rom> -no-reboot` (plan line 77; `plans/harness-console-channels.md` Design 3.5: stdio chardev named `rosxcon`, never `-nographic`, `signal=off` keeps Ctrl+C a byte). `resolve_boot_medium` answers the `Kernel` variant; data disks and NICs are refused by `supports` being false.
- **M3: the `riscv64` `PlatformFacts` are pinned here even though the kernel crate is M4.** `name "riscv64"`, package `riscv64`, manifest `arch/riscv/riscv64/Cargo.toml`, target specs `rosx-riscv64.json` / `rosx-riscv64-user.json`, dirs `rosx-riscv64` / binary `riscv64` / user dir `riscv64-user`. Registering the runner makes `cargo xtask verify` and `Stage2Flavor::for_arch` reach riscv64 paths that do not exist until M4 — the plan's own sequencing accepts this; the M3 gate (`check` + the three crates' unit tests) does not touch them.
- **M3: the `runner-crates-stay-directly-under-arch` decision gets its revisit note** in the same commit (the plan's instruction when the registry gains a second family).
- **M4: the `Platform` impl and `virt.rs` land with their first callers, not with the crate skeleton.** The plan's M4 line names both, but every `Platform` associated type (`Cpu`, `ElfArch`, `PortIo`) is an M5 deliverable by the plan's own M5 line, and M4 halts before `Kernel::new::<P>()` — a `Platform` impl in M4 would be production surface with no caller (AGENTS.md), and `virt.rs`'s addresses have no reader until the PLIC dispatch (M5) and `uartd` (M6). M4 delivers the rest of its line; the two items move to M5 with this record as the reason.
- **M4: the build flow goes behind the runner as `PlatformRunner::flow_support() -> FlowSupport { user_apps, boot_disk, integration }`.** This discharges M1's deferral ("a platform's build creates a boot disk at all" is the platform's decision): x86 answers `{true, true, true}`; riscv64 answers `{false, false, false}` in M4 and flips `user_apps` at M5 and `integration` at M6, each with its milestone. `xtask`'s `build`/`run` consult it (no apps, no boot disk, empty-ROM pack for riscv64), `verify` skips platforms without `integration` with a printed note, `image` refuses a platform without `boot_disk`, and `launch` attaches the NIC only when `supports(Ne2k)` — a second production caller of `supports`.
- **M4: the riscv64 ROM in M4 is empty.** `pack_rom` with an empty roster writes the valid 12-byte zero-file image; the kernel's `[ROM] … files=0` line proves the validate path. The per-arch roster (bootstrap minus the device apps) lands at M5 when the first riscv user ELF exists.
- **M4: the FDT handoff is `a0` = hartid, `a1` = DTB pointer**, and `boot.S` parks every hart but 0, clears `.bss`, sets `sp` and points `stvec` at a spin loop (M5 replaces it with `trap.S`). `main.rs` sizes the blob with a new `fdt::declared_totalsize` probe (the parser validates `totalsize ≤ blob.len()`, so the length must come from the header before the slice exists), parses, and builds `MemoryBlocks`: free from `kernel_phys_end` to the top of RAM minus every reserved range, plus the FDT blob and the initrd as `Held` blocks. The ROM is the initrd window from `/chosen`; the milestone halts through SBI `shutdown` after the `[ROM]` line.
- **M5: the trap contract.** `stvec` points at the 4-byte-aligned `trap_vector` trampoline (M0 lesson 1); the trampoline saves every GP register into a 256-byte stack frame (`sp` is `frame + 256`), calls the Rust `trap_dispatch`, and on the way out sets `sstatus.SPIE` unconditionally before `sret` — the plan's contract "IF=0 from entry, IF=1 only at user return". `sepc` and `sstatus.SPP` are **per-hart** and ride in the frame's last two slots (30 = SPP, 31 = sepc): a context switch inside `trap_dispatch` lets a nested trap overwrite them, and `sret`'s SPP←U side effect makes a back-to-back resume drop the task into U-mode — the exit restores both from the frame before `sret`. A synchronous trap that is not an `ebreak` panics with `scause`/`sepc`/`stval` printed; the M0 spin `stvec` target is deleted. `Cpu::enable_interrupts`/`disable_interrupts`/`are_interrupts_enabled` are `sstatus.SIE` bit ops in `arch/riscv/riscv64/src/cpu.rs` — no new `kernel/src` call sites, so `irq-mask-allowlist.txt` does not move.
- **M5: the syscall edge is `ebreak`, not `ecall`.** `medeleg` does not delegate S-mode `ecall` (M0: `0xf4b509` lacks bit 9), so an `ecall` would land in OpenSBI; `ebreak` is delegated and arrives at `stvec` with `scause = 3`. Number in `a7`, arguments in `a0..a2`, result in `a0`; the handler advances `sepc` by the instruction length (4 when `instr & 3 == 3`, else 2 — the `c.ebreak` lesson), writes the result into the frame's `a0` slot and calls `kernel().maybe_resched()` — the only forced context-switch site, mirroring x86's `syscall_handler`. `handle_syscall` only routes and `decode` stays pure (`syscall-edge.md`).
- **M5: the tick is the SBI TIME extension re-armed from the trap.** The S-timer trap (`scause = 0x8000_0005`) runs the registered handler for IRQ 0 (`SYSTEM_TIME_MS += 10`, `request_resched`), re-arms with SBI `set_timer` at `rdtime + timebase/100` (100 Hz, timebase from the FDT), then `maybe_resched`. OpenSBI's pending first timer (M0 lesson 5) takes the same path before the first arm. `rdtime` is a new `read_time()` in `riscv-generic::csr` — one new `unsafe` token, recorded like the others.
- **M5: external IRQs are PLIC claim-then-dispatch.** The S-external trap (`scause = 0x8000_0009`) claims at hart 0 / S-context 1, calls `kernel::platform::interrupt::dispatch_irq(source)` and completes the source; `PlicController` implements the kernel `InterruptController` over `riscv_generic::plic::Plic` (`unmask` = priority 1 + enable + threshold 0 once at install; `eoi` = complete). Level-triggered lines stay masked until `IrqClear` — the kernel dispatch core owns that, unchanged.
- **M5: the context-switch frame is `ra`, `s0`–`s11`, `a0`, `a1` (15 slots).** `swap_context` starts with `sstatus.SIE` cleared (the x86 pair does `cli`); `a0` carries the resume return value and the first dispatch's `param1`, `a1` the `param2`. `initialize_stack` writes the same frame the pops expect. A task's first dispatch therefore enters with SIE = 0 and gains SIE = 1 at its first trap exit — the same preemption ramp x86 has (a task's IF returns at its first syscall boundary); idle wakes through `wfi` after `idle_entry`'s `enable_interrupts`.
- **M5: `RiscvPortIo` refuses by panicking with its name.** The port has no port-I/O bus; `PORT_POOL` is empty so the kernel rejects every port syscall before the bus is touched, and no ROM daemon names a port. `MMIO_POOL` stays empty in M5; the UART window enters it at M6 with `uartd`.
- **M5: the riscv boot plan and roster.** `service rom:vfsd`, `service rom:inputd`, `run rom:mount ram /`, `handoff rom:shell`; `kstatsd` is scheduled as on x86. The shell is the only missing piece as a *console* — `uartd` and the injector are M6. The riscv `rom_apps` roster is the bootstrap set minus `atad`, `blockd`, `attach`, `ps2d` (mount, vfsd, inputd, shell, init); `FlowSupport.user_apps` flips true; the full ram-root roster and `unpack.recipe` are M7.
- **M5: `elf_arch` patches `R_RISCV_RELATIVE` (3 — `R_RISCV_32` is 1, `R_RISCV_64` is 2) as `base + addend` and `image_loaded` is `fence.i`** — the plan's icache-coherence hook, with the M2 `ElfArch::image_loaded` seam as its first non-x86 caller.

## Milestones

### M0 — pin the behaviour

**Prerequisite (`plans/harness-console-channels.md`).** Executed and landed: `tests-integration` has the `OutputChannel` and `KeyInjector` seams (commit `63ca205`, PR #233). The plan branch base `d68d2c3` predated it, so `origin/main` (through #234) was merged into `claude/hopeful-faraday-57cpwd` (merge commit `e4bf62e`) before M0 work began. The prerequisite is present and verified.

**Edits.** One new test, `kernel/src/elf/mod.rs::elf::tests::accepts_a_riscv_e_machine`: builds a minimal ELF64 with `e_machine = 0xF3` (EM_RISCV) and asserts both `inspect` and `load_into` accept it (the loader does not gate on `e_machine`; the entry point is treated as an in-image offset). This pins that today's `kernel/src/elf` loads a RISC-V image without change.

**Already pinned — recorded, not duplicated.**
- `PortAuthority` behaviour (`kernel/src/port_authority.rs`, 20+ tests): acquire admits a pool span and a strict subrange, rejects an out-of-pool range and a range straddling two entries, answers busy on an overlap with another task's grant, is idempotent for the holder already covering the range, releases (handing the range to the next holder), revokes (freeing the range), and fails beyond capacity / answers busy before capacity on a full table.
- Revoke at termination on both paths (`kernel/src/lifecycle/mod.rs`): `terminate_runs_the_five_teardown_steps_in_order` (Exit) and `kill_of_a_ready_task_teardowns_then_retires` (Kill), both driving `ForRevokingPortGrants`.
- x86 runner command lines (`arch/x86/x86-runner/src/lib.rs`, 22 tests): `pinned_full_vector_interactive_x86_64`, `pinned_full_vector_interactive_x86_32`, `pinned_full_vector_headless_x86_64`, `pinned_full_vector_headless_x86_32`, and the `ne2k_isa` / `ne2k_pci` attach variants.

**Gates.**
- `cargo xtask check` → **PASS**, exit 0, head `77089ce` (clean tree, suite `m0-check`, log `target/suite-logs/m0-check.log`). An earlier run at `e4bf62e` also passed but the tree was dirty with the new test; the verdict above belongs to the committed head.
- `cargo test -p kernel -- --test-threads=1` → **735 passed; 0 failed** (includes `elf::tests::accepts_a_riscv_e_machine`, confirmed individually: 1 passed).
- The spike transcript is below.

**Spike.** A throw-away `#![no_std]` crate at `/tmp/opencode/riscv-spike` (not committed) linked at `0x80200000`, run under `qemu-system-riscv64 -machine virt -cpu rv64 -smp 1 -m 128M -display none -kernel <elf> -initrd <64B> -serial stdio -no-reboot` with an injected `'X'` on stdin. It re-proves the plan's "Today" spike facts and adds the trap-handling lessons M4/M5 need.

Re-proven facts (QEMU 10.2.1 / OpenSBI v1.8 / SBI runtime 3.0):

- **Entry.** `a0` = hart id = `0`, `a1` = FDT pointer = `0x87e00000` (at 128 MiB), `sstatus` = `0x8000000200006000`, **`sstatus.SIE` = 0 at entry**. Boot-hart ISA `rv64imafdch_zic64b_…_sstc_…` (includes `sstc`, `zicntr`).
- **FDT (runtime, as OpenSBI passes it).** Root props `#address-cells`, `#size-cells`, `compatible`, `model`. **`timebase-frequency` = `10000000` is a property of `/cpus`** (depth 2), not the root — same in the `dumpdtb` fixture. **`/chosen`** carries `linux,initrd-start` = `0x84200000` and `linux,initrd-end` = `0x84200040` (both 64-bit, len 8), plus `stdout-path` and `rng-seed`. OpenSBI adds `reserved-memory`, `mmode_resv0@80040000`, `mmode_resv1@80000000`. Devices present: `serial@10000000`, `plic@c000000`, `clint@2000000`.
- **`ebreak` / `medeleg`.** Bit 3 delegated (OpenSBI prints `MEDELEG = 0xf4b509`). A norvc `ebreak` (`0x00100073`) traps to `stvec` with `scause = 3` and **`sepc` advances 4**; a `c.ebreak` (`0x9002`) traps with `scause = 3` and **`sepc` advances 2**. The advance rule the kernel must use: **instruction length is 4 when `instr & 3 == 3`, else 2.**
- **Timer / tick.** `rdtime` is readable in S-mode (OpenSBI sets `mcounteren.TM`): a direct read returned `0xb072b`. SBI legacy `set_timer` (EID `0x54494D45`, FID 0, `a0` = absolute time) returns `0` (success). The S-timer interrupt (`scause = 0x8000…5`, `sie.STIE` bit 5) is delegated via `mideleg` and delivered; re-armed from the handler at 100 Hz it counted **84 ticks** in a short run. The timer is 10 MHz.
- **UART IRQ.** With `IER = 1` on the 16550 at `0x10000000`, PLIC priority for source 10 = 1, the enable word at `0x0c002080` (hart 0, S-mode context 1) bit 10 set, threshold at `0x0c201000` = 0 and `sie.SEIE` (bit 9) on, an injected `'X'` raised an external interrupt (`scause = 0x8000…9`): **claim at `0x0c201004` returned 10 and the byte read from `0x10000000` was `'X'`.**
- **Console / SBI.** SBI legacy putchar (EID `0x01`, FID 0) works. `sbi_get_version` (BASE FID 0) returned `0`; the DBCN probe returned `-2` — both anomalies recorded under Decisions taken; neither affects the legacy-putchar console decision.

Trap-handling lessons for M4/M5 (each cost real rework in the spike; see Friction log):

1. **The trap vector must be 4-byte aligned with `stvec[1:0] = 0` (Direct).** A Rust function on RV64C can be only 2-byte aligned, so `trap_handler as usize` had `[1:0] = 0b10` (a reserved mode); writing it to `stvec` sent every trap into OpenSBI's silent kernel re-entry loop. Fix: a `.balign 4` assembly trampoline (`trap_vector: call trap_handler; sret`) as the `stvec` target.
2. **The trap handler must be an ordinary function called from the trampoline, not an inline `sret` marked `options(noreturn)`.** `noreturn` lets the compiler omit the function epilogue, so the callee-saved registers (`s1`–`s5`) the handler clobbers are never restored; after `sret` the interrupted code runs on corrupted registers (observed as a load-access fault on `ld a1, 0x8(s1)` immediately after the timer handler returned). The `call handler; sret` trampoline keeps the normal call/return convention and restores everything.
3. **`mip`, `mcause` and `medeleg` are M-mode CSRs.** Reading them from S-mode raises an illegal instruction (observed as an illegal-instruction loop from `csrr mip`). The S-mode views are `sip`, `scause`, and there is no S-mode read of `medeleg` — delegation is proven functionally.
4. **On an unexpected trap OpenSBI re-enters the kernel at `0x80200000` with `a1 = 0`** (no FDT pointer). The kernel entry must tolerate a null FDT (the spike guards `fdt_ptr != 0`) rather than fault on it.
5. **OpenSBI leaves a pending S-timer interrupt.** The first S-timer trap fires the instant `sstatus.SIE` is set, before the kernel's own first `set_timer`; the trap handler must handle a timer interrupt it has not yet armed.
6. Clean shutdown is SBI SRST (EID `0x53525354`, FID 0); with `-no-reboot` QEMU then exits 0.

Spike transcript (abridged to the load-bearing lines; full run exits 0):

```
Boot HART MIDELEG           : 0x0000000000001666
Boot HART MEDELEG           : 0x0000000000f4b509
[SPIKE] boot 1
a0 hartid: : 0x00 a1 fdt: : 0x0000000087e00000 sstatus: : 0x8000000200006000
[SPIKE] sstatus.SIE at entry: 0
[SPIKE] node cpus
[SPIKE] timebase-frequency found at depth : 2 value 10000000
[SPIKE] node chosen
[SPIKE]   prop linux,initrd-end len 8
[SPIKE] chosen : linux,initrd-end (len 8): 0x0000000084200040
[SPIKE]   prop linux,initrd-start len 8
[SPIKE] chosen : linux,initrd-start (len 8): 0x0000000084200000
timebase-frequency: : 10000000 from-fdt=1 initrd: : 0x0000000084200000..0x0000000084200040
sbi spec: : 0x00000000 dcnp probe: : 0xfffffffe
rdtime direct: : 0x00000000000b072b
[SPIKE] planted ebreaks
[T] enter scause 0x0000000000000003 sepc 0x000000008020165c stval 0x000000008020165c
[T] enter scause 0x0000000000000003 sepc 0x0000000080201660 stval 0x0000000080201660
ebreak1 (norvc): scause=: 0x03 len=: 4 ebreak2 (c.ebreak): scause=: 0x03 len=: 2
[T] enter scause 0x8000000000000005 sepc 0x0000000080201a90 stval 0x0000000000000000
[H] timer rearm next 0x00000000000d2894 rc 0x0000
[SPIKE] first arm next 0x00000000000d44e3 rc 0x0000
[SPIKE] interrupts on, waiting
[T] enter scause 0x8000000000000005 sepc 0x0000000080201c9a stval 0x0000000000000000
[H] timer rearm next 0x00000000000ee88f rc 0x0000
[SPIKE] loop 0x00000001 ticks 2
[SPIKE] uart irq: claimed 10 byte='X'
[X] exit at iterations 84 ticks 84 bytes 1
ticks: : 84 bytes: : 1 last: : X traps: : 87
[SPIKE] done
```

The first S-timer trap (`sepc 0x80201a90`, before `first arm`) is OpenSBI's pending interrupt firing the instant `sstatus.SIE` is set — lesson 5. The UART external interrupt arrives after the 10-trap marker cap, so it is evidenced by the `uart irq: claimed 10 byte='X'` line and the final `bytes: 1`, not by a `[T]` marker.

### M1 — runner boot-medium seam and capabilities (x86 only)

**Edits.**

- `arch/runner-core/src/lib.rs`: new `BootMedium { Disk(PathBuf), Kernel { elf, initrd } }` and `Capability { Ata, Ne2k }`; `SessionSpec.boot_disk: PathBuf` becomes `SessionSpec.boot: BootMedium`; `PlatformRunner` gains `resolve_boot_medium(kernel_elf) -> Result<BootMedium, ImageError>`, `interactive_data_disks() -> Vec<PathBuf>` and `supports(Capability) -> bool`.
- `arch/x86/x86-runner/src/lib.rs`: the trait impl resolves the unified disk (`resolve_boot_medium` wraps the former `run_medium`, now private), serves the persistent HDD (`interactive_data_disks` wraps the former `persistent_hdd_data_disks`, now private) and answers `supports == true` for both capabilities. `qemu_command` now matches `spec.boot`: `Disk` produces the unchanged pinned vectors; `Kernel` is refused by an `UnsupportedRequest` naming the platform, the kernel and the initrd. Data-disk and NIC attaches are gated on `supports(Ata)` / `supports(Ne2k)` — the production caller of `supports` — with refusals naming the request. New tests: `trait_path_refuses_a_direct_kernel_boot_by_name`, `the_trait_resolves_the_unified_disk_as_the_boot_medium`, `both_x86_runners_support_every_declared_capability`; the `session_spec` helper wraps `BootMedium::Disk` and every pinned command-vector test is otherwise unmodified.
- `arch/x86/x86-runner/src/main.rs`: the `cargo run` binary goes through the trait (`resolve_boot_medium`, `interactive_data_disks`) instead of the free functions.
- `arch/runner-registry/src/lib.rs`: `pub use x86_runner::chain;` — the registry hides the x86 chain kit (the todo's "an x86-only crate the registry hides").
- `xtask`: `Cargo.toml` drops `x86-runner`; `boot_disk.rs` uses `runner_registry::chain` and the trait (`prepare_medium` returns `BootMedium` and prints per variant; `interactive_data_disks` is gone — `launch` calls the runner); `boot_image.rs` and its re-exports (`PARTITION_START_LBA`, `STAGE2_HEADER_MAGIC`, `STAGE2_IMAGE_LBA`, consumed by `boot_test.rs`) come from `runner_registry::chain`; `main.rs`'s `launch` takes the `BootMedium`.
- `tests-integration`: `Cargo.toml` drops `x86-runner`; `fat_disk.rs` uses `runner_registry::chain`; `qemu.rs`'s `headless_command` wraps `BootMedium::Disk`.
- `xtask/arch-rules.txt`: the `xtask` and `tests-integration` lines lose `x86-runner`.
- Deleted: `docs/todo/boot-disk-builder-is-x86-specific.md` and `docs/todo/runner-direct-kernel-and-capabilities.md` (completed by this milestone).
- Docs in the same commit: `docs/architecture/boot-media-and-harness.md` (the "Platform runners" paragraph now describes the treaty methods, `BootMedium`, `Capability` and the registry-hidden chain kit; the "residual coupling" claim is gone), `docs/decisions/runner-crates-stay-directly-under-arch.md` (its consequence bullet cited the two todos), `.claude/skills/design-review/references/subsystem-map.tsv` (rows for `arch/runner-core/*` and `arch/runner-registry/*`).

**No behaviour change on x86 — the proof.** The pinned command vectors (`pinned_full_vector_interactive_x86_64`, `pinned_full_vector_interactive_x86_32`, `pinned_full_vector_headless_x86_64`, `pinned_full_vector_headless_x86_32`, the NE2000 attach vectors, `trait_path_reproduces_the_pinned_vectors_for_every_arch_and_mode`, `interactive_default_matches_the_launch_sequence_exactly`) are unmodified and pass; `supports` is `true` for both capabilities on both x86 runners, so the new guards never fire; the `run_medium` error texts are pinned by their existing tests and unchanged.

**Deferred to M4 with a reason.** A `prepare_boot_disk` trait *method* (the todo's other option): its first caller is the riscv build flow, which decides whether a platform's build creates a boot disk at all. Moving the volume-fill orchestration (app roster, ROM, stage-chain ISA audits) into the runner before that caller exists would move xtask policy with no proof of shape. The chain *kit* — what `xtask` and the harness actually needed from `x86_runner` — is behind the registry now, which is what retires the todos.

**Gates.**

- `cargo xtask check` → **PASS**, exit 0, head `ea3fd92` (clean tree, suite `m1-check`, log `target/suite-logs/m1-check.log`). An earlier run at `a827e75` also passed but the tree was dirty with the M1 edits; the verdict above belongs to the committed head.
- `cargo xtask test` (x86_64) → **PASS**, exit 0, head `ea3fd92` (clean tree, suite `m1-test`, log `target/suite-logs/m1-test.log`: 2427 passing test lines across every `tests-integration` target, boot-test 26 checkpoints / 0 failures / 2 skipped for the missing x86_32 disk). An earlier run at `a827e75` also passed with the same shape on the dirty tree.

**Review questions (design-review checklist).**

1. *Does each claim in a document match the code?* The "Platform runners" paragraph of `boot-media-and-harness.md` and the consequence bullet of `runner-crates-stay-directly-under-arch.md` were rewritten in this commit to describe the new treaty; the plan's "Today" bullets are a dated snapshot and stay.
2. *Which types does this module name from a lower layer?* `xtask` and `tests-integration` name only `runner-core` types (trait, `BootMedium`, `SessionSpec`) and the registry; no concrete runner type. `x86-runner` names only `runner-core`.
3. *Who can call the release path with the wrong route?* No release path exists here. The boot medium has one resolver (`PlatformRunner::resolve_boot_medium`); `SessionSpec.boot` carries its result and `qemu_command` refuses a medium the platform lacks by name.
4. *What does the create-one, release-one loop cost?* Not applicable — host-side launch plumbing, no runtime loop.
5. *What was added to `system` or `protocol/*`?* Nothing.
6. *Which numbers are now old?* None; the plan's M1 line is fulfilled by this commit and the deferred `prepare_boot_disk` method is recorded above with its M4 trigger.
7. *What is the x86_32 cost?* None — the change is host-side tooling; no guest code, no footprint or instruction change on either port.

### M2 — `MmioAcquire` / `MmioRelease` and `ElfArch::image_loaded`

**Edits.**

- `system/src/syscall_numbers.rs`: `MmioAcquire = 46`, `MmioRelease = 47` (the shift from the plan's 45/46 is recorded in Decisions taken), `TryFrom` arms and the round-trip test.
- `system/src/error.rs`: the five `Mmio*` codes in the `0x05xx` band, `from_code` arms, `ALL_ERROR_CODES` 38 → 43.
- `system/src/boot_disk.rs`: `("mmio", Directory::Tests)`; the roster test renamed forty-five → forty-six; the Tests taxonomy list gains `mmio`.
- `kernel/src/platform/mmio.rs`: `MmioRange { base, len }` with a checked `contains`.
- `kernel/src/platform/platform.rs`: `Platform::MMIO_POOL: &'static [MmioRange]`; both x86 ports declare `&[]` (`arch/x86/x86_64/src/main.rs`, `arch/x86/x86_32/src/main.rs`).
- `kernel/src/platform/elf.rs`: `ElfArch::image_loaded(&self, base, len)` with no default; the x86 ports implement it as a no-op (`arch/x86/*/src/elf_arch.rs`).
- `kernel/src/mmio_authority.rs`: `MmioAuthority` mirroring `PortAuthority` for `usize` ranges — pool validated once kernel-side, exclusive across tasks (`MmioRangeBusy`), idempotent for the holder, bounded grant table (`MmioGrantTableFull`, capacity 8), exact-match release, revoke of every window; zero-length and wrapping requests are `MmioRequestInvalid`. Unit tests cover every outcome including capacity via a leaked pool.
- `kernel/src/lifecycle/`: `LifecyclePorts.mmio` slot, the teardown revokes MMIO grants right after port grants, `TaskLifecycle::production(port, mmio)`; the Fake test gains a `RevokeMmio` event and the five teardown-order tests pin the new step (the "five steps" test is renamed to six).
- `kernel/src/ports/driven.rs`: `ForRevokingMmioGrants`.
- `kernel/src/syscall/mmio.rs`: the `Mmio` domain — `MmioHost { acquire, release }`, pure `decode`, `handle` mapping acquire success to the granted base and release success to 0.
- `kernel/src/syscall/mod.rs`: `Domain::Mmio` routing; the domain-map test gains the pair; two stub-kernel tests prove not-in-pool (empty stub pool) and release-denied.
- `kernel/src/syscall/hosts.rs`: `KernelMmioHost` resolving the caller task and forwarding to `kernel().ports.mmio`.
- `kernel/src/kernel.rs`: `PortAccess.mmio`, the production `MmioAuthority::new(P::MMIO_POOL)` leaked next to the port authority; the stub kernel carries `STUB_MMIO_POOL = &[]`; `StubElfArch` gains the `image_loaded` no-op (as does `task.rs`'s stub).
- `kernel/src/elf/mod.rs`: `load_into32`/`load_into64` call `elf_arch.image_loaded(base, layout.span)` once after relocation; `MockElfArch` records the call and a new test pins "once per load, both classes".
- `usrlib/src/syscall.rs`: `Syscall::mmio_acquire` (answers the granted base) and `mmio_release`.
- `usrlib/src/error.rs`: `MmioError` mirror plus its rows in the totality and catch-all tests.
- `usrlib/src/mmio.rs`: `MmioWindow` — `acquire`, `base`, `len`, bounds-checked `read8/16/32` and `write8/16/32` over two private volatile helpers, released on `Drop`; tests pin the bounds rejection.
- `apps/mmio/`: the probe app (approved treaty change, Decisions taken); workspace member, `xtask/src/arch.rs` `USER_APPS` 45 → 46, `xtask/arch-rules.txt` arrow `mmio: system usrlib`.
- `tests-integration/tests/mmio_probe.rs`: boot, run `mmio`, expect the not-in-pool line.
- Docs in the same commit: `docs/architecture/syscall-edge.md` (the domain list and a paragraph for the pair), `docs/decisions/rom-map-assumes-flat-address-space.md` (the sentence the plan asked for), `docs/rationale/mmio-window-volatile-access.md` (new, linked from the two helpers), `docs/decisions/gate-baseline-unsafe-raised-2026-12-19.md` + `xtask/style-baseline.txt` (usrlib 65 → 67), `.claude/skills/design-review/references/subsystem-map.tsv` (row for `kernel/src/mmio_authority.rs`).

**New `unsafe` tokens** (`record-unsafe-or-baseline-raise`; the plan pre-approves these as `MmioWindow`'s only unsafe):

- `usrlib/src/mmio.rs:38` — `read_register` performs a volatile device-register read; register semantics cannot be expressed in safe Rust and the address is bounds-checked against the acquired window before the pointer is formed.
- `usrlib/src/mmio.rs:45` — `write_register` performs a volatile device-register write; same reasoning as the read helper.

**Gates.** All four rerun clean at head `f19158f` after the commit; the earlier same-command runs on the pre-commit tree passed identically.

- `cargo xtask check` → **PASS**, exit 0, head `f19158f` (clean tree, suite `m2-check-clean`, 16 s, log `target/suite-logs/m2-check-clean.log`).
- `cargo test -p kernel -- --test-threads=1` → **PASS**, exit 0, head `f19158f` (clean tree, suite `m2-kernel-units-clean`, log `target/suite-logs/m2-kernel-units-clean.log`: 754 passing, was 735 at M1).
- `cargo test -p system -p usrlib` → **PASS**, exit 0, head `f19158f` (clean tree, suite `m2-sys-usrlib-clean`, log `target/suite-logs/m2-sys-usrlib-clean.log`: 129 + 54 + 3 passing).
- x86_64 integration case → **PASS**, exit 0, head `f19158f` (clean tree, suite `m2-integration-clean`, `--test mmio_probe`, log `target/suite-logs/m2-integration-clean.log`: 1 passed — the probe boots QEMU, runs `mmio` in the shell and sees `mmio probe: acquire refused: MMIO range not in the platform pool`).

**Review questions (design-review checklist).**

1. *Does each claim in a document match the code?* `syscall-edge.md`'s domain list and the new paragraph describe the shipped files; the flat-address-space decision's sentence matches `mmio-grant-returns-the-physical-address.md`.
2. *Which types does this module name from a lower layer?* The kernel authority names only `system::error` and kernel types; the syscall domain names nothing from `system` beyond numbers and error codes; `usrlib` names only `system` error codes. No arrow in `xtask/arch-rules.txt` moved.
3. *Who can call the release path with the wrong route?* Release is exact-match on (task, base, len): a foreign or partial span is `MmioAccessDenied`, and termination revokes by task, so no stale grant survives `Exit` or `Kill`.
4. *What does the create-one, release-one loop cost?* The grant table is a fixed array of 8 slots scanned linearly — no allocation, no unbounded growth; `Drop` releases exactly what `acquire` took.
5. *What was added to `system` or `protocol/*`?* The pre-approved syscall pair, the five error codes and the one `APP_DIRECTORIES` row (approved 2026-12-19, Decisions taken). No wire format changed.
6. *Which numbers are now old?* The plan's 45/46 for the pair — superseded by the approved 46/47 (Decisions taken).
7. *What is the x86_32 cost?* Two no-op fns (`image_loaded`, the empty pool) and two never-callable syscall arms; no footprint or ISA change — `image_loaded` is a plain call the linker can drop on x86.

### M3 — `riscv-generic` and the runner

**Edits.**

- `arch/riscv/riscv-generic/`: the new family-shared crate (workspace member), sole dependency `input-protocol`:
  - `src/fdt.rs`: the bounds-checked FDT walker — memory, `/memreserve/` + `/reserved-memory` entries, the `/chosen` initrd window, `timebase-frequency` (root or `/cpus`) and the `/soc` device list (`reg`-before-`compatible` tolerated via a pending range). Explicit `#address-cells`/`#size-cells` zeros are honoured; only unset values fall back to the 2/2 default. Tests: the two committed fixtures, a synthetic blob, every truncation of the fixture rejected, bad magic/version/header/token/reserve-map/unterminated-name rejections, and a 4000-round single-byte mutation sweep that must never panic.
  - `tests/fixtures/virt-128M.dtb` and `virt-128M-initrd.dtb`: real `qemu-system-riscv64 -machine virt,dumpdtb=…` output (QEMU 10.2.1); the initrd fixture generated with `-initrd` so `/chosen` carries `linux,initrd-start = 0x84200000`, `linux,initrd-end = 0x84200040`.
  - `src/sbi.rs`: SBI extension/function/error constants, the pure `decode_error`, and the riscv64-gated `ecall` wrappers (`console_putchar`, `set_timer`, `shutdown`).
  - `src/csr.rs`: supervisor CSR address constants, the `sstatus`/`sie`/`sip` bit helpers and the `supervisor_csr!` macro generating riscv64-gated `csrr`/`csrw` accessor pairs (the CSR address is an instruction immediate, so each accessor is generated from a hex literal).
  - `src/plic.rs`: the PLIC register frame (priority `0x0+4*source`, enable `0x2080+…`, threshold `0x200000+ctx*0x1000`, claim/complete `+4`) with source/context bounds checks on every public method; host tests build the struct over a heap register image in-module — no test-only production constructor.
  - `src/ansi_input.rs`: the M6-contract decoder — CR/LF → `'\n'`, `0x08`/`0x7f` → `'\u{8}'`, `ESC [ A..D` → `KEY_ARROW_*`, a lone ESC stays pending (`pending_escape`/`take_pending_escape` for uartd's timeout), unknown escapes drop the ESC and decode the byte normally, control bytes pass through, bytes ≥ 0x80 drop.
- `arch/riscv/riscv-runner/`: the new runner crate — `RISCV64` static, the pinned `riscv64` `PlatformFacts` (Decisions taken), `resolve_boot_medium` deriving the ROM at `<target>/riscv64-user/rom.img` with a pinned refusal when it is missing, the pinned command vector (plan line 77 / Design 3.5), refusals by name for the `Disk` medium, data disks and NICs, `supports` false, `interactive_data_disks` empty. Nine unit tests pin the facts, the full vector, the refusals and the ROM resolution.
- `arch/runner-registry/`: `RUNNERS` 2 → 3 with `&riscv_runner::RISCV64`; the name-list tests follow (`all_lists_every_runner_in_order` renamed from `all_lists_both_runners_in_order`).
- `tests-integration/src/arch.rs`: the two registry-name pins updated to `x86_64, x86_32, riscv64` (the valid-values panic text and the order test).
- Root `Cargo.toml`: the two new members. `xtask/arch-rules.txt`: `riscv-generic: input-protocol`, `riscv-runner: runner-core tempfile`, and the `runner-registry` line gains `riscv-runner`.
- Docs in the same commit: `AGENTS.md` (the RISC-V platform line), `docs/architecture/boot-media-and-harness.md` (the "Platform runners" paragraph gains the riscv runner), `docs/decisions/runner-crates-stay-directly-under-arch.md` (status `decided` + the Revisit section the plan's trigger asked for), `docs/rationale/riscv-machine-seams.md` (new, linked from the three unsafe seams), `docs/decisions/gate-baseline-unsafe-raised-2026-12-19-2.md` + `xtask/style-baseline.txt` (riscv-generic 0 → 6), `.claude/skills/design-review/references/subsystem-map.tsv` (rows for both new crates).

**New `unsafe` tokens** (`record-unsafe-or-baseline-raise`; the six are the milestone's machine seams, pre-approved in Decisions taken):

- `arch/riscv/riscv-generic/src/csr.rs:46` — the `csrr` read is inline asm because a CSR address is an instruction immediate; no safe Rust accessor exists, and the macro generates one function per fixed supervisor address.
- `arch/riscv/riscv-generic/src/csr.rs:54` — the `csrw` write; same immediate-address reasoning as the read pair.
- `arch/riscv/riscv-generic/src/plic.rs:26` — `Plic::new` casts the board's fixed physical base to a register-frame pointer; the safety contract (a live PLIC frame) is documented and the only production caller forms the base from `virt.rs`.
- `arch/riscv/riscv-generic/src/plic.rs:32` — the volatile register read; device-register semantics cannot be expressed in safe Rust and every offset is bounded by `MAX_SOURCES`/`MAX_CONTEXTS` and range-checked before the call.
- `arch/riscv/riscv-generic/src/plic.rs:37` — the volatile register write; same reasoning as the read helper.
- `arch/riscv/riscv-generic/src/sbi.rs:46` — the `ecall` asm carrying the SBI register contract (`a7`/`a6`/`a0..a1`); firmware calls have no safe Rust path, and only the typed wrappers reach it.

(The two `usrlib/src/mmio.rs` lines above are M2's, already recorded in that section.)

**Sequencing note.** Registering the runner makes `cargo xtask verify` and `Stage2Flavor::for_arch` reach riscv64 paths that do not exist until M4 — the plan's own sequencing accepts this; `cargo xtask check` drives only the x86_64 spec and is unaffected (verified: it passes with riscv64 registered).

**Gates.** All rerun clean at head `d9186ec` after the commit; the earlier same-command runs on the pre-commit tree passed identically.

- `cargo xtask check` → **PASS**, exit 0, head `d9186ec` (clean tree, suite `m3-check-clean`, 16 s, log `target/suite-logs/m3-check-clean.log`).
- `cargo test -p riscv-generic -p riscv-runner -p runner-registry` → **PASS**, exit 0, head `d9186ec` (clean tree, suite `m3-crates-clean`, log `target/suite-logs/m3-crates-clean.log`: 26 + 9 + 2 passing across the three crates).

**Review questions (design-review checklist).**

1. *Does each claim in a document match the code?* The AGENTS.md platform line, the boot-media paragraph's runner sentences and the two decision files were updated in this commit; the plan's M3 text is fulfilled by it.
2. *Which types does this module name from a lower layer?* `riscv-generic` names only `input-protocol` (`KEY_*` constants); `riscv-runner` names only `runner-core`; the registry names the three runners. No arrow moved except the two new ones and the registry's.
3. *Who can call the release path with the wrong route?* `riscv-runner` refuses every medium and device class it lacks by name (`Disk`, data disks, NIC); the ROM path has one resolver with a pinned refusal text.
4. *What does the create-one, release-one loop cost?* Not applicable — no runtime loop; the PLIC grant model lands with the kernel in M5.
5. *What was added to `system` or `protocol/*`?* Nothing; `input-protocol` is only read.
6. *Which numbers are now old?* None; the plan's M3 lines are fulfilled by this commit.
7. *What is the x86_32 cost?* None — host-side crates only; no guest code changes on either port. The only x86-visible diff is the registry's name list in two harness unit-test pins.

### M4 — the `riscv64` kernel prints its banner

**Edits.**

- `arch/runner-core/`: `FlowSupport { user_apps, boot_disk, integration }` (Debug) and the `PlatformRunner::flow_support()` method — the discharge of M1's deferred `prepare_boot_disk` decision (Decisions taken).
- `arch/x86/x86-runner/`: `{true, true, true}` with the test `both_x86_runners_run_the_full_flow`; `arch/riscv/riscv-runner/`: `{false, false, false}` with `the_m4_flow_supports_nothing_yet` (flips `user_apps` at M5, `integration` at M6).
- `xtask/`: `build_platform()` gates the app roster, the ROM and the boot disk on `flow_support()`; `pack_rom_with(&[], spec)` writes the empty-ROM image for riscv64; `launch` attaches the NIC only when `supports(Ne2k)` (the second production caller of `supports`); `verify` skips platforms without `integration` with a printed note; `image` refuses platforms without `boot_disk`; `pack_rom` creates the ROM's parent dir; the usage text lists riscv64 for `build`/`run`.
- `arch/riscv/riscv64/` (new kernel crate, workspace member, `xtask/arch-rules.txt` line `riscv64: kernel riscv-generic system`):
  - `rosx-riscv64.json` / `rosx-riscv64-user.json`: rv64imac lp64, code model medium, atomic width 64, PIC for the user spec.
  - `linker.ld`: text at `0x80200000` with `.text.init` first, `__bss_start`/`__bss_end`, a 64 KB `.stack` NOLOAD, `kernel_phys_end` at the image end.
  - `src/boot.S`: parks every hart but 0, clears `.bss`, sets `sp` to `_stack_top`, points `stvec` at a spin loop (M5 replaces it with `trap.S`), calls `kernel_main(a0, a1)`.
  - `src/main.rs`: `SbiConsole` as `KernelOutput`; the FDT blob sized by `fdt::declared_totalsize` before `parse`; `MemoryBlocks` carved free from `kernel_phys_end` to the top of RAM minus the FDT's reserved ranges (fixed-capacity sort, no allocation), with the FDT blob and the initrd window as `Held` blocks; `bootstrap` → `[KERNEL] Initializing` → ROM validate → `[ROM] addr=… size=… files=…` → SBI shutdown. `window_at` is the single physical-address-to-slice seam.
- `arch/riscv/riscv-generic/`:
  - `src/sbi.rs`: the console extension is the **classic** legacy EID `1`, not the legacy DBCN `0x10` — OpenSBI v1.8 on QEMU 10.2.1 answers DBCN with `SBI_ERR_NOT_SUPPORTED` and prints nothing; the ecall loop was silent until the swap (evidence in `docs/rationale/riscv-machine-seams.md`).
  - `src/fdt.rs`: **allocation-free** — the two heap lists became fixed-capacity arrays (`MAX_RESERVED_REGIONS`/`MAX_SOC_DEVICES`, public) with `TooManyReserved`/`TooManySocDevices` errors; `parse` runs before the memory bootstrap while the kernel's global allocator is still un-backed, so any `Vec` push panics with "MemoryManager not bootstrapped" (that panic is how the constraint was found). New test `a_reserve_map_with_too_many_regions_is_rejected`. Also `declared_totalsize` (the header probe the kernel needs before the blob slice exists).
  - `src/csr.rs`: the accessor macro now emits CSR *names* (`csrr {0}, name`), not hex numbers — LLVM rejects hex CSR operands in inline asm — and the operand order matches the instruction (`csrr` reads into `{0}`, `csrw` writes from `{0}`).
- Docs in the same commit: `docs/rationale/riscv-machine-seams.md` (the console EID invariant, the CSR-name fact, the no-allocation invariant, the M4 boot evidence, `window_at`'s link target), `docs/decisions/gate-baseline-unsafe-raised-2026-12-19-3.md` + `xtask/style-baseline.txt` (riscv64 0 → 7), `.claude/skills/design-review/references/subsystem-map.tsv` (row for `arch/riscv/riscv64/*`).

**New `unsafe` tokens** (`record-unsafe-or-baseline-raise`; the seven are the kernel's firmware-handoff seams):

- `arch/riscv/riscv64/src/main.rs:31` — `#[unsafe(no_mangle)]` exports `kernel_main` because `boot.S` `call`s the symbol by name; the symbol name is the ABI between the boot assembly and Rust.
- `arch/riscv/riscv64/src/main.rs:44` — the `window_at` call site for the initrd: a firmware-owned RAM window the FDT's `/chosen` declares, valid for the kernel's life.
- `arch/riscv/riscv64/src/main.rs:57` — the `unsafe extern "C"` block names the linker-provided `kernel_phys_end` symbol; the linker script guarantees it exists at the image end.
- `arch/riscv/riscv64/src/main.rs:69` — `window_at` is the single seam turning a physical address into a slice; its safety contract is documented and it links the rationale.
- `arch/riscv/riscv64/src/main.rs:70` — `from_raw_parts` over firmware-owned physical RAM; no safe Rust path exists for a raw physical address.
- `arch/riscv/riscv64/src/main.rs:74` — the `window_at` call site for the FDT header (the first 8 bytes at the `a1` pointer).
- `arch/riscv/riscv64/src/main.rs:77` — the `window_at` call site for the whole FDT blob, sized from the header the previous window read.

**Gates.** All rerun clean at head `55cb46b` after the commit; the earlier same-command runs on the pre-commit tree passed identically (`m4-check-pre`, 19 s). The by-hand M4 line: `cargo xtask run riscv64` packed the empty ROM, booted and printed `[KERNEL] Bootstrapped`, the `[MEMORY]` map lines (free `0x80216ef0-0x90000000` from `kernel_phys_end`, the FDT blob and the initrd as held blocks, 253 MB total), `[KERNEL] Initializing` and `[ROM] addr=0x88200000 size=12 files=0`, then shut down through SBI — two direct QEMU captures plus the xtask run, all identical.

- `cargo xtask check` → **PASS**, exit 0, head `55cb46b` (clean tree, suite `m4-check-clean`, 17 s, log `target/suite-logs/m4-check-clean.log`).
- `cargo test -p riscv-generic -p riscv-runner -p runner-registry` → **PASS**, exit 0, head `55cb46b` (clean tree, suite `m4-crates-clean`, log `target/suite-logs/m4-crates-clean.log`: 28 + 10 + 2 passing across the three crates).
- `cargo xtask build riscv64` → **PASS** (kernel ELF + empty ROM + medium prepared; exercised inside the run gate above).

**Review questions (design-review checklist).**

1. *Does each claim in a document match the code?* The rationale's EID/CSR/no-allocation claims were written from the boot evidence in this commit; the M3 section's "hex literal" line is superseded by the M4 record above (historical logs are not rewritten); the subsystem-map gains the crate row.
2. *Which types does this module name from a lower layer?* `riscv64` names only `kernel`, `system`, `riscv-generic` (the `arch-rules` line); `runner-core` gains a plain data struct; `xtask` reads the trait, never the platform crates.
3. *Who can call the release path with the wrong route?* The build flow is gated by `flow_support()` per platform — a riscv64 build cannot silently produce an x86 boot disk, and `image` refuses by name.
4. *What does the create-one, release-one loop cost?* Not applicable — the empty ROM is one fixed 12-byte image; the grant table lands with the device daemons in M5/M6.
5. *What was added to `system` or `protocol/*`?* Nothing.
6. *Which numbers are now old?* None; the plan's M4 lines (minus the `Platform` impl and `virt.rs`, deferred to M5 with the Decisions-taken record) are fulfilled by this commit.
7. *What is the x86_32 cost?* None — no x86 guest code changed; the only x86-visible diffs are the `flow_support` impl and the xtask flow gates, both covered by host tests and the gate.

### M5 — traps, tick, context switch, syscalls, `init`

**Edits.**

- `arch/riscv/riscv64/src/trap.S` (new): the `stvec` target — `.balign 4` `trap_vector`, a 256-byte stack frame holding all 30 GP registers (s0@0 … t6@232) with `sepc` in slot 31 (offset 248) and the `sstatus.SPP` bit in slot 30 (offset 240). The exit restores `sepc` and SPP from the frame before `sret` and sets `sstatus.SPIE` unconditionally. The SPP ride is the milestone's core fix: `sstatus.SPP` is per-hart and `sret` clears it as a side effect, so a task resumed after a nested trap (outer `ebreak` + inner timer) ran two back-to-back `sret`s and the second read SPP=0 — dropping the task into U-mode, where `csrr sstatus` (via `mask_interrupts` → `are_interrupts_enabled`) is illegal. Proof: a per-trap ring buffer showed sstatus bit 8 flipping 1→0 exactly across the timer-trap handling (n=89 SPP=1 → n=90 SPP=0). The frame convention lives in the asm comment.
- `arch/riscv/riscv64/src/interrupts.rs` (new): `init(timebase)` installs `PlicController` and registers the IRQ 0 handler; `enable_timer` sets `sie.STIE|SEIE` and arms; `arm_timer` re-arms SBI `set_timer` at `read_time() + timebase/100` (100 Hz, panics by name on a too-small timebase); `trap_dispatch` routes `scause = 3` to `handle_syscall(a7, a0, a1, a2)` with the result into the frame's `a0` slot and `sepc` advanced by the instruction length (4 when `instr & 3 == 3`, else 2 — the `c.ebreak` lesson), `0x…5` to `dispatch_irq(0)` + re-arm, `0x…9` to a PLIC claim at S-context 1 + dispatch, and panics by `scause`/`sepc`/`stval` on anything else. `SYSTEM_TIME_MS` advances 10 ms per tick; the timer and syscall arms end in `kernel().maybe_resched()` — the only forced context-switch site.
- `arch/riscv/riscv64/src/context_switching.S` (new): `swap_context` — 15-slot frame `ra`, `s0`–`s11`, `a0`, `a1`; clears `sstatus.SIE` on entry (the x86 pair's `cli`); a null store pointer means first dispatch (store nothing); `a0` carries the resume return value and `param1`, `a1` the `param2`.
- `arch/riscv/riscv64/src/cpu.rs` (new): the `Cpu` impl — `enable/disable/are_interrupts_enabled` as `sstatus.SIE` bit ops, `halt` as `wfi`, `initialize_stack` writing the 15-slot frame the pops expect, `swap_context` over the extern symbol; `RiscvPortIo` panics by name (no port-I/O bus; `PORT_POOL`/`MMIO_POOL` stay empty until M6's `uartd`); the two `global_asm!` includes.
- `arch/riscv/riscv64/src/interrupt_controller.rs` (new): `PlicController` over `riscv_generic::plic::Plic` at the board base, S-context 1, `MAX_IRQ` 15 — `mask` = PLIC disable, `unmask` = priority 1 + enable, `eoi` = complete, threshold 0 at construction. Level-triggered lines stay masked until `IrqClear` (the kernel dispatch core owns that, unchanged).
- `arch/riscv/riscv64/src/elf_arch.rs` (new): `apply_relocation` patches `R_RISCV_RELATIVE` (3 — LLVM/psabi numbering: `R_RISCV_32` is 1, `R_RISCV_64` is 2) as `base + addend`; `image_loaded` is `fence.i`, the M2 seam's first non-x86 caller.
- `arch/riscv/riscv64/src/virt.rs` (new): the board's fixed addresses — PLIC `0x0c00_0000`, S-context 1. The FDT stays authoritative for RAM and the initrd.
- `arch/riscv/riscv64/src/main.rs`: the `Platform` impl (empty port/MMIO pools, MLFQ); `interrupts::init` from the FDT timebase, `kernel.setup()`, `kstatsd` scheduled, `init` ELF loaded with the riscv boot plan (`service rom:vfsd`, `service rom:inputd`, `run rom:mount ram /`, `handoff rom:shell`) and `kernel.start()`. `memory_blocks` adds the FDT blob and the initrd window to the **reserved** list as well as the held list — the free region previously overlapped both `Held` blocks and the allocator handed out memory the ROM and the FDT still occupied.
- `arch/riscv/riscv64/src/boot.S`: `stvec` points at `trap_vector`; the M0 spin target is deleted.
- `arch/riscv/riscv-generic/src/csr.rs`: `SIE_STIE`; the `supervisor_csr_read!` macro (`read_scause`, `read_stval`); `read_time` (the free-running counter, safety block links the rationale).
- `arch/riscv/riscv-generic/src/plic.rs`: `disable(context, source)` — the mask half of `InterruptController` — with its own-context-bit test.
- `arch/riscv/riscv-generic/src/sbi.rs`: `EXTENSION_SET_TIMER` was `0x5447_4D00`, a typo of the spec's `0x5449_4D45` ("TIME"); every `set_timer` answered `NOT_SUPPORTED` silently until the fix (the timer still fired from OpenSBI's pending first arm, which is why boot looked alive but the tick never re-armed).
- `arch/riscv/riscv-runner/`: `FlowSupport.user_apps` flips true; `user_dir_name` `riscv64-user` → `rosx-riscv64-user` (cargo names the target dir after the spec file, and the tests had pinned the wrong name).
- `usrlib/src/arch/riscv64.rs` (new) + `usrlib/src/arch/mod.rs`: the `raw_syscall` stub — `ebreak` under `.option norvc` (so the assembler cannot compress it to 2-byte `c.ebreak`), `a7` number, `a0..a2` args, `a0` result. `usrlib/src/runtime.rs`: the argv cast names `core::ffi::c_char` (the x86 `i8` spelling is the same type on riscv but the intent is the C ABI).
- `xtask/src/arch.rs`: `RISCV64_APPS` — the bootstrap roster minus `atad`, `blockd`, `attach`, `ps2d`; `spec_of` picks it by facts name. `xtask/arch-rules.txt` + `arch/riscv/riscv64/Cargo.toml`: riscv64 gains `input-protocol` and `vfs-protocol` (the boot plan names their services). `.cargo/config.toml`: the `rosx-riscv64-user` link args.
- Docs in the same commit: `docs/rationale/riscv-machine-seams.md` (the read-only CSR pair and `read_time`), `docs/architecture/boot-media-and-harness.md` + `docs/architecture/kstatsd-and-rom.md` (the ROM-roster claims went false for riscv64 — both now name the per-arch rosters), `docs/decisions/gate-baseline-unsafe-raised-2026-12-20.md` + `xtask/style-baseline.txt` (riscv-generic 6 → 8, riscv64 7 → 18, usrlib 67 → 68). The subsystem-map gains no line: the only unmapped changed path is `.cargo/config.toml`, and no architecture doc owns it — it is pure build tooling (AGENTS.md Toolchain notes territory).

**New `unsafe` tokens** (`record-unsafe-or-baseline-raise`, base `7bab1de`; 15 added, 1 removed — the `runtime.rs` argv cast is the same site re-typed):

- `arch/riscv/riscv-generic/src/csr.rs:73` — the `supervisor_csr_read!` accessor: `csrr` is inline asm because a CSR address is an instruction immediate; the same reasoning as M3's read/write pair, and `scause`/`stval` carry no meaningful S-mode write.
- `arch/riscv/riscv-generic/src/csr.rs:93` — `read_time`: the firmware-delegated free-running counter; the ≤6-line safety block links `docs/rationale/riscv-machine-seams.md`.
- `arch/riscv/riscv64/src/cpu.rs:46` — `initialize_stack` writes the 15-slot initial context frame through `from_raw_parts_mut`; the region is the task's own freshly allocated stack and the frame convention is pinned by `context_switching.S`'s pops.
- `arch/riscv/riscv64/src/cpu.rs:61` — `swap_context` hands the scheduler's raw stack pointers across `asm!` and the extern symbol; a context switch has no safe Rust path (mirrors x86_64's `cpu.rs`).
- `arch/riscv/riscv64/src/cpu.rs:73` — `wfi` in `halt`; a privileged wait instruction with no safe wrapper.
- `arch/riscv/riscv64/src/cpu.rs:111` — the `unsafe extern "C"` block names the linker-provided `swap_context`; the symbol name is the ABI between Rust and `context_switching.S`.
- `arch/riscv/riscv64/src/elf_arch.rs:13` — `apply_relocation` writes `base + addend` through a raw pointer; the bytes are the loaded image's own GOT slot inside kernel-owned memory.
- `arch/riscv/riscv64/src/elf_arch.rs:20` — `fence.i`; the icache-coherence instruction with no safe wrapper.
- `arch/riscv/riscv64/src/interrupt_controller.rs:14` — `Plic::new` at the board's fixed PLIC base; the safety contract is the rationale's, and the base is a `virt.rs` constant.
- `arch/riscv/riscv64/src/interrupts.rs:67` — `#[unsafe(no_mangle)]` exports `trap_dispatch` because `trap.S` `call`s the symbol by name; the symbol name is the ABI.
- `arch/riscv/riscv64/src/interrupts.rs:69` — the frame pointer from `trap.S` dereferenced as `&mut TrapFrame`; the frame is this trap's own stack allocation, live for the call.
- `arch/riscv/riscv64/src/interrupts.rs:76` — `read_unaligned` of the instruction word at `sepc` to size the `ebreak` (4 vs 2 bytes); the address is the trapping instruction inside the kernel-owned image.
- `arch/riscv/riscv64/src/interrupts.rs:87` — `Plic::new` at the board base to claim and complete the external source; same contract as the controller's.
- `usrlib/src/arch/riscv64.rs:3` — the `ebreak` syscall stub asm carrying the syscall register contract (`a7` number, `a0..a2` args, `a0` result); no safe Rust path to a trap instruction.
- `usrlib/src/runtime.rs:38` — the argv `CStr` walk (re-typed to `core::ffi::c_char`): `argc`/`argv` are kernel-provided at fixed user addresses and the walk is bounded by `argc`.

**Gates.** All rerun clean at head `7164f90` after the commit; the earlier same-command runs on the pre-commit tree passed identically (`m5-check` 31 s, `m5-crates`, `m5-build`). The by-hand M5 line: the rebuilt kernel booted to the `rose>` prompt with `[INIT] boot plan of 4 steps`, zero `[IRQGUARD]` lines, no panic, and the stack watermark tripwire silent (two captures, `m5-boot9.log` pre-commit and `m5-boot10.log` on the committed head, identical). kstatsd is silent by design (an IPC service that binds and waits) and the boot completing without panic is its liveness evidence.

- `cargo xtask check` → **PASS**, exit 0, head `7164f90` (clean tree, suite `m5-check-clean`, 17 s, log `target/suite-logs/m5-check-clean.log`).
- `cargo test -p riscv-generic -p riscv-runner -p runner-registry` → **PASS**, exit 0, head `7164f90` (clean tree, suite `m5-crates-clean`, log `target/suite-logs/m5-crates-clean.log`: 29 + 10 + 2 passing across the three crates).
- `cargo xtask build riscv64` → **PASS** (clean tree, suite `m5-build-clean`, log `target/suite-logs/m5-build-clean.log`: kernel recompiled, ROM packed, medium resolved; the boot above ran its output).

**Review questions (design-review checklist).**

1. *Does each claim in a document match the code?* The rationale's CSR sentence now covers the read-only pair and `read_time`; the M5 Decisions-taken lines were corrected to the landed code (15-slot frame with `s0`, `trap_dispatch`, `R_RISCV_RELATIVE` 3, the SPP ride) before commit; no other doc claim changed truth.
2. *Which types does this module name from a lower layer?* `riscv64` names only `kernel`, `system`, `riscv-generic`, `input-protocol`, `vfs-protocol` (the `arch-rules` line, sorted); nothing in `kernel/` or `system/` names riscv; `usrlib`'s stub uses only `core::arch`.
3. *Who can call the release path with the wrong route?* `swap_context`'s frame pointers come only from the scheduler; the trap frame only from `trap.S`; `Plic::new` only from the two board-base call sites. A boot plan naming a service the ROM lacks surfaces through the log-and-continue boot policy — roster and plan live in the same commit (`RISCV64_APPS` and the `main.rs` plan), so they cannot drift silently.
4. *What does the create-one, release-one loop cost?* Tasks: each `initialize_stack` frame is 120 bytes of the task's own stack, freed with the group (the existing rule). The PLIC claim is matched by the kernel dispatch core's `eoi`; a claim with no matching complete would wedge the source — `dispatch_irq` owns that pairing, unchanged from x86.
5. *What was added to `system` or `protocol/*`?* Nothing — the boot plan reuses `system::boot_plan` and the existing service names.
6. *Which numbers are now old?* The M4 line "the M0 spin `stvec` target is deleted" is fulfilled here; the M1 test `the_m4_flow_supports_nothing_yet` became `the_m5_flow_supports_user_apps_but_no_disk_and_no_integration` (a test name is not a historical log).
7. *What is the x86_32 cost?* None — no x86 guest code changed; the xtask diff is the roster selection and the `.cargo/config.toml` gains a new target section.

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.

M0 | spike wrote `trap_handler as usize` to `stvec`; the RV64C function was 2-byte aligned so `stvec[1:0]=0b10` (reserved) sent every trap into an OpenSBI silent re-entry loop (`boot 1..10920`, `a1=0`) | TASK | ~1 round
M0 | spike ended the trap handler with `asm!("sret", options(noreturn))`; the compiler dropped the epilogue, leaving `s1`-`s5` clobbered, and the interrupted code faulted on `ld a1,0x8(s1)` right after the timer handler returned | TASK | ~1 round
M0 | spike read `csrr mip` from S-mode to print trap context; `mip` is M-mode, so it raised an illegal-instruction loop | TASK | 0
M0 | a throw-away `dumpdtb` check-python printed the owning node with an off-by-one and suggested `timebase-frequency` was at the root; re-running with the correct path showed it under `/cpus`, matching the runtime FDT | ENV-TRAP | 0
M1 | an edit to x86-runner lib.rs duplicated persistent_hdd_data_disks and dropped the qemu_command signature line in one replace; caught by re-reading the file before compiling | TASK | ~0
M1 | the write tool emitted x86-runner main.rs without a final newline; the first m1-check gate run failed check-style on it (first-run gate failure) | TASK | ~0
M2 | a `///` rationale link on `MmioWindow::read8` was rejected by check-style: `outer_item_extent` ends an item at the first depth-0 comma, so `-> Result<u8, MmioError>` cut the extent before the `unsafe`; moved the doc onto comma-free private helpers (`read_register`/`write_register`), which also cut the new unsafe tokens from 6 to 2 | ENV-TRAP | ~1 round
M2 | the write tool again dropped final newlines on newly created files; check-style caught all seven in the first gate run | TASK | ~0
M3 | the fdt synth test built its header by `extend`ing onto a pre-sized `vec![0u8; 40]`, so every field landed 40 bytes late and the first parse read the padding as the magic; a cell dump pinned it in one round | TASK | ~1 round
M3 | the FDT cells fallback treated an explicit `#size-cells = <0>` as unset and demanded 12 bytes for `cpu@0`'s 4-byte `reg`; the fixture parse failed until cells became `Option` pairs and only unset values fell back to 2/2 | TASK | ~1 round
M3 | the PLIC `unsafe fn` doc block ran to 7 lines and check-style's 6-line comment ceiling rejected it; compressed the rationale into the summary lines | ENV-TRAP | ~0
M4 | the csr macro emitted hex CSR operands in inline asm and swapped the csrr/csrw operand order; LLVM rejects hex CSR operands, so the accessors could not assemble into working code until they became CSR names | TASK | ~1 round
M4 | the SBI console used the legacy DBCN extension (EID 0x10); OpenSBI v1.8 answers it SBI_ERR_NOT_SUPPORTED and prints nothing, so the kernel ran 121 ecalls into silence; a QEMU -d int trace plus the M0 spike's classic-EID putchar pinned the swap to EID 1 | ENV-TRAP | ~2 rounds
M4 | fdt::parse kept its heap lists, but parse runs before the memory bootstrap while the kernel's global allocator is un-backed; the first boot panicked with MemoryManager not bootstrapped and the lists became fixed-capacity arrays | TASK | ~1 round
M4 | the window_at doc block ran to 7 lines and check-style's 6-line ceiling rejected it again (third plan step in a row); compressed to the summary lines | ENV-TRAP | ~0
M5 | both trap.S and context_switching.S initially saved frames without s0; the first context switch clobbered the scheduler's frame pointer and faults appeared one layer removed from the cause | TASK | ~2 rounds
M5 | sepc was assumed per-task; it is a per-hart CSR read at trap time, and a task switched out mid-trap resumed with the wrong one until it rode in frame slot 31 | TASK | ~1 round
M5 | the boot killer: sstatus.SPP is per-hart and sret clears it as a side effect, so a task resumed with a nested trap frame ran two back-to-back srets and the outer one dropped it into U-mode, where csrr sstatus (via mask_interrupts) is illegal; a per-trap ring buffer of (scause, sstatus, sepc) showed bit 8 flipping 1→0 exactly across the timer-trap handling, and the fix rides SPP in frame slot 30 like sepc | TASK | ~3 rounds
M5 | the free region started at kernel_phys_end without excluding the FDT blob and the initrd, which were already held blocks; the allocator handed out memory the ROM and the FDT occupied and the first allocations corrupted them until both entered the reserved list too | TASK | ~1 round
M5 | EXTENSION_SET_TIMER was written 0x5447_4D00, a transposition of the spec's 0x5449_4D45; every set_timer answered NOT_SUPPORTED silently, and the tick only looked alive because OpenSBI's pending first timer kept firing | TASK | ~1 round
M5 | R_RISCV_RELATIVE was first written 2, which is R_RISCV_COPY; the psabi numbering (R_RISCV_32=1, R_RISCV_64=2, RELATIVE=3) came from LLVM's ELFRelocs/RISCV.def and readelf on the built init (66 RELATIVE entries in .rela.dyn) | MISSING-FACT | ~1 round
M5 | the runner's user_dir_name was riscv64-user but cargo names the target dir after the spec file (rosx-riscv64-user), so the ROM resolve path missed its own build output; the M3 tests had pinned the wrong name | TASK | ~1 round
M5 | the usrlib argv cast spelled the C char type i8 (the x86 spelling); core::ffi::c_char states the intent and is the same type on riscv | TASK | ~0
