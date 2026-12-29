# RISC-V shared kernel code — implementation evidence log

Parent document: `plans/riscv-generic-kernel.md`. Base: `main@b6f42f3`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.
- M1: the shared `elf_arch` patches a `usize` and names the type `RiscvElfArch`, as the plan's Design table says; `fence.i` is gated `#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]` so the crate builds for the host. The plan expected a decision record per step that moves `unsafe`; `new-unsafe.sh --block main` reports 0 added / 3 removed lines — a pure move plus the dedup of the two port copies — so the record `docs/decisions/gate-baseline-unsafe-raised-2026-12-27.md` says "move, not a raise" (the new crate's path key reads as 0 -> 3 only because the ratchet is path-keyed; the ports drop 18 -> 15 each, so over the three crates this PR moves — `riscv-generic-kernel`, `riscv32`, `riscv64` — the total falls 36 -> 33; `riscv-generic`, untouched, holds 9 more and is outside the set).
- M2: each port keeps its `Clock` instance as a port-owned `pub static CLOCK` in `interrupts.rs`; the shared crate holds the type and the arithmetic, not the instance. Reason: the port owns its clock's lifetime (it is initialised from the FDT at boot), and this continues the tick pattern "the port holds the state, the shared crate holds the math". M3 may need the instance reachable from the shared `cpu` module; if so, the static moves into the crate and this decision is revisited there.
- M3: revisited as anticipated — the `CLOCK` static now lives in the crate's `clock` module. The shared `cpu` module (`get_system_time`) and the shared timer arm must read the one instance, and a library cannot name a binary's static; each linked kernel still gets exactly one instance, initialised from its FDT at boot.
- M4: the shared `memory_blocks` takes the RAM top via `ram_top` on both widths instead of riscv64's plain sum; the overflow case saturates rather than wraps, which is strictly safer and unreachable on virt's flat maps. The port's interrupt init crosses into the shared `kernel_main` as a `fn(u64)` parameter — the plan keeps the port's `interrupts.rs` (init + timer_handler) port-owned, and a function pointer is the narrowest seam.

## Milestones

### M0 — pin the behaviour

No code change; the port code is assembly and hardware glue, so the integration suites are the characterisation tests. Head `405c9323` (branch merge of `main@5e25910f` into the plan branch), tree clean.

Gate, in order:

1. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` — **PASS**, exit=0, head `405c932312e9`, 252 s (`target/suite-logs/m0-check.log`). The gate is green on the unchanged tree.
2. `cargo xtask build riscv64` — built `target/rosx-riscv64/release/riscv64`.
3. `ROSX_ARCH=riscv64 ROSX_KERNEL_ELF=$PWD/target/rosx-riscv64/release/riscv64 cargo test -p tests-integration -- --test-threads=1` — first run FAILED at one target: `kstats_mem::load_run_kill_cycles_do_not_erode_used_memory`, `timed out after 30s waiting for output containing "uptime:"`. The QEMU register dump showed a healthy supervisor-timer trap, not a crash: the test's prompt wait had passed and the report for the command it sent never arrived — the input-stall timeout class of `docs/todo/riscv-input-stall-flake.md` (this step initially classified it as the slow-first-boot shape; the PR review corrected that — sighting ten in the todo, which states exactly what this record shows: no transcript tail was recorded in this log, so the partial-echo evidence belongs to the M3/M4 sightings only). Single-target rerun of the same kernel: **2 passed / 0 failed, 1.50 s**. Full-suite second run: **190 passed / 0 failed / 6 ignored**. The second full run is the verdict.
4. `cargo xtask build riscv32` — built `target/rosx-riscv32/release/riscv32`.
5. `ROSX_ARCH=riscv32 ROSX_KERNEL_ELF=$PWD/target/rosx-riscv32/release/riscv32 cargo test -p tests-integration -- --test-threads=1` — **190 passed / 0 failed / 6 ignored**, first run, no flake.

What it proves: on the unchanged tree both RISC-V ports build and boot to the shell, and every integration case that runs on a disk-less NIC-less virt machine passes. This is the baseline M1–M4 must not move: any behaviour change the extraction introduces shows up as a diff against these numbers on the same commands.

Not run: the x86_64/x86_64-mmu/x86_32 suites and `cargo xtask verify` (M0 is RISC-V-only by the plan; `cargo xtask check` already covers the host-side unit tests of every workspace crate).

### M1 — create the crate; move the controller and the ELF code

M0's commit is `03f687c6`.

Edits:

- New crate `arch/riscv/riscv-generic-kernel` (`Cargo.toml`, `src/lib.rs` with `#![cfg_attr(not(test), no_std)]`), workspace member added to `Cargo.toml`.
- `git mv` of `virt.rs`, `interrupt_controller.rs` and `elf_arch.rs` out of `arch/riscv/riscv64/src/`; the identical `riscv32` copies deleted. `virt` keeps the `riscv_generic::virt::{UART0, UART0_LEN}` re-export plus `PLIC` and `S_CONTEXT`.
- `elf_arch` becomes one `RiscvElfArch`: the relocation patch is a `usize` write (8 bytes on riscv64, 4 on riscv32 — the same widths the two port copies used), and `fence.i` is gated `#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]` so the crate builds for the host.
- Both ports rewired: `main.rs` drops the three `mod` lines and names `riscv_generic_kernel::elf_arch::RiscvElfArch` and `riscv_generic_kernel::virt::{UART0, UART0_LEN}`; `interrupts.rs` imports `PlicController`, `PLIC` and `S_CONTEXT` from the new crate. Each port's `Cargo.toml` gains the path dependency.
- `xtask/arch-rules.txt`: new line `riscv-generic-kernel: kernel riscv-generic`; the `riscv32` and `riscv64` lines gain `riscv-generic-kernel`. Arrows point down only: ports -> new crate -> `kernel`/`riscv-generic`.
- `HAZARD_ROOTS` in `xtask/src/check_style.rs` gains `arch/riscv/riscv-generic-kernel/` (array 7 -> 8), as the plan's Gates section says.

Unsafe record: `new-unsafe.sh --block main` reports **0 added, 3 removed** lines — a pure move plus the dedup of the two port copies; `new-unsafe.sh --check plans/riscv-generic-kernel-impl.md main` exits 0. The ratchet is path-keyed, so the new crate reads as 0 -> 3: `cargo xtask check-style --update-baseline --allow-increase "<move, not a raise: ...>"` recorded `docs/decisions/gate-baseline-unsafe-raised-2026-12-27.md` and rewrote the baseline (riscv32 18 -> 15, riscv64 18 -> 15, new key 3; over the three crates this PR moves — `riscv-generic-kernel`, `riscv32`, `riscv64` — the total falls 36 -> 33; `riscv-generic`, untouched, holds 9 more and is outside the set). No new unsafe code exists.

Gate (RISC-V gate on the tree this commit captures):

1. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check` — **PASS**, exit=0, head `03f687c6bb5e`, 44 s, verdict carries DIRTY-TREE because the gate ran on the working tree before this commit; the commit's own pre-commit hook re-ran the full gate green on the committed content.
2. `cargo xtask build riscv64` and `cargo xtask build riscv32` — both built.
3. `ROSX_ARCH=riscv64 ROSX_KERNEL_ELF=$PWD/target/rosx-riscv64/release/riscv64 cargo test -p tests-integration -- --test-threads=1` — **190 passed / 0 failed / 6 ignored**, identical to the M0 baseline.
4. `ROSX_ARCH=riscv32 ROSX_KERNEL_ELF=$PWD/target/rosx-riscv32/release/riscv32 cargo test -p tests-integration -- --test-threads=1` — **190 passed / 0 failed / 6 ignored**, identical to the M0 baseline.

What it proves: the shared code links and boots on both widths from one copy — the `usize` patch width and the `fence.i` cfg gate behave per target — and no integration case moved against M0.

Not run: the x86 and psx suites (the change touches no x86 or psx code path; `cargo xtask check` covers their host surfaces).

### M2 — move the clock

M1's commit is `daedef79`.

Edits:

- New module `clock` in `riscv-generic-kernel`: `Clock` holds the system time as two `AtomicU32` words, the timebase as an `AtomicUsize` (each port keeps its current width: 64-bit on riscv64, 32-bit on riscv32) and the next deadline as two `AtomicU32` words. The read is the high-low-high retry; the arithmetic is `riscv_generic::tick` (`wrapping_add`, `le`), as the plan's Clock section says. Methods: `init`, `system_time_ms`, `add_system_time_ms`, `tick_delta`, `begin` (first deadline: now + one tick), `rearm` (deadline + one tick, resync to now + one tick when the deadline has passed), private `store_deadline`. `TICK_RATE_HZ` (100) moved here; `MS_PER_TICK` (10) stays with each port's timer handler.
- **This changes riscv64**, which used `AtomicU64` for `SYSTEM_TIME_MS`, `TIMEBASE_HZ` and `NEXT_DEADLINE` and a plain `fetch_add`/`<=` path. Both widths now run the two-word mechanism the plan chose; the read is sound on one hart because the timer handler is the only writer and runs with SIE=0 (`docs/decisions/riscv-single-hart-no-smp.md`), the same argument riscv32 already carried.
- Each port keeps its `Clock` instance as `pub static CLOCK` in `interrupts.rs` (the port owns the instance; the shared crate holds the mechanism, the continuation of "the port holds the state, the shared crate holds the math", `docs/decisions/riscv-tick-is-the-sbi-timer.md`). The timer path stays in each port: `init`, `enable_timer`, `arm_timer`, `timer_handler` remain, now delegating to `CLOCK.begin`/`CLOCK.rearm`/`CLOCK.add_system_time_ms`. `cpu.rs` reads `CLOCK.system_time_ms()`; the port-local `tick_delta`, `store_deadline`, `system_time_ms` and the `AtomicU64`/`AtomicU32` statics are gone.
- Host tests (`cargo test -p riscv-generic-kernel`): carry across the high word (`2^32 - 10 + 10 == 2^32`), a deadline behind the clock resyncs to now + one tick and a future deadline advances by one tick, and a timebase too small for the tick panics. 3 passed / 0 failed.

Gate (RISC-V gate):

1. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check cargo xtask check` — **PASS**, exit=0, head `daedef796185`, 38 s, DIRTY-TREE (the gate ran on the working tree this commit captures; the commit's pre-commit hook re-ran the full gate green on the committed content).
2. `cargo xtask build riscv64` and `cargo xtask build riscv32` — both built clean.
3. `ROSX_ARCH=riscv64 ROSX_KERNEL_ELF=$PWD/target/rosx-riscv64/release/riscv64 cargo test -p tests-integration -- --test-threads=1` — **190 passed / 0 failed / 6 ignored**, identical to M0/M1.
4. `ROSX_ARCH=riscv32 ROSX_KERNEL_ELF=$PWD/target/rosx-riscv32/release/riscv32 cargo test -p tests-integration -- --test-threads=1` — **190 passed / 0 failed / 6 ignored**, identical to M0/M1.

What it proves: the 64-bit clock state now lives as two 32-bit words on riscv64 too, the carry and the resync arithmetic is host-tested, and no integration case moved against the M0 baseline. The `mem`-based cases (kstats_mem, boot_and_exit_status, stress) exercise `get_system_time` on both widths.

Not run: the x86 and psx suites (no x86 or psx code path touched).

### M3 — move the CPU and trap code

M2's commit is `aaac6310`.

Edits:

- New module `cpu` in `riscv-generic-kernel` (RISC-V-only via `#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]` in `lib.rs`; the host build skips it, as the plan's table says): `RiscvCpu` implements the whole `Cpu` trait. `FRAME_BYTES` is `15 * size_of::<usize>()` (120 on riscv64, 60 on riscv32 — the two port values), `FRAME_SLOTS` derives from it. `setup()` arms the first deadline (`CLOCK.begin`) after setting SIE/STIE/SEIE — the old `enable_timer` body. The `swap_context` extern declaration lives here; the definition stays in each port's `context_switching.S` via `global_asm!`.
- New module `trap` (same cfg gate): `TrapFrame` (32 `usize` slots — 256 bytes on riscv64, 128 on riscv32, matching each `trap.S`), the slot constants, and `trap_dispatch` with all four arms. The interrupt bit is `(1 << (usize::BITS - 1))` as the plan's Causes section says, replacing the two hand-written 64-bit/32-bit constants. The timer arm is shared outright: `dispatch_irq(TIMER_IRQ)`, `CLOCK.rearm(read_time())`, `set_timer` — the two ports' `arm_timer` bodies were already identical after M2. `TIMER_IRQ` is `pub` here; the ports import it.
- The `CLOCK` static moved from each port into the crate's `clock` module (revising the M2 decision as that entry anticipated): the shared `cpu` module's `get_system_time` and the shared timer arm must reach the one instance, and a library cannot name a binary's static. Each linked kernel still gets exactly one instance.
- Each port keeps its assembly: `main.rs` now carries the `global_asm!` lines for `boot.S`, `context_switching.S` and `trap.S`; the port `cpu.rs` files are deleted. Each port's `interrupts.rs` keeps only `init` (clock init, `PlicController` install, timer-handler registration) and `timer_handler`.
- `main.rs` names `riscv_generic_kernel::cpu::RiscvCpu` as `Platform::Cpu` on both ports.

Unsafe record (`new-unsafe.sh --block main`: added 4, removed 15 — the move plus the dedup of the two port copies):

- `arch/riscv/riscv-generic-kernel/src/trap.rs:34` — `#[unsafe(no_mangle)]` exports `trap_dispatch` so the port's `trap.S` can `call` it; the name is the ABI between the assembly and the crate.
- `arch/riscv/riscv-generic-kernel/src/trap.rs:36` — the frame pointer comes from `trap.S` (`mv a0, sp`); the dereference is the only way to read the trapped registers.
- `arch/riscv/riscv-generic-kernel/src/trap.rs:43` — reads the trapped instruction at `sepc` to size the `ebreak` advance (4 or 2 bytes); the address is user memory the kernel may not trust, hence the unaligned read.
- `arch/riscv/riscv-generic-kernel/src/trap.rs:55` — the PLIC register frame at the fixed MMIO address `PLIC`; hardware access, no safe Rust alternative.

The `cpu.rs` unsafe lines (the frame slice write, the `swap_context` register-tying asm, `wfi`, the extern block) are byte-identical to the port lines they replace, so the script counts them as moves, not additions. `new-unsafe.sh --check plans/riscv-generic-kernel-impl.md main` — see below.

The ratchet: shared 3 -> 11, riscv32 15 -> 7, riscv64 15 -> 7; the three-crate total falls 33 -> 25 (dedup of the two port copies). `cargo xtask check-style --update-baseline --allow-increase "<reason>"` recorded `docs/decisions/gate-baseline-unsafe-raised-2026-12-27-2.md`.

Unverified claim settled — build half: `nm target/rosx-riscv64/release/riscv64` shows `trap_dispatch` as a global text symbol (`T`) in the linked binary, provided by the library crate and referenced from the port's `trap.S`; `swap_context` and `trap_vector` are the port's `global_asm!` symbols. The boot half is settled by the integration suites below.

Gate (RISC-V gate):

1. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-check cargo xtask check` — **PASS**, exit=0, head `aaac63105ebe`, 39 s, DIRTY-TREE (the gate ran on the working tree this commit captures; the commit's pre-commit hook re-ran the full gate green on the committed content).
2. First riscv64 run: every target passed except the last, `waitset_timer_order`, which timed out after 60 s waiting for `waitset complete: 3 rounds ok` (the boot itself reached the prompt; the output tail showed a partial echo). Single-target rerun of the same kernel: **1 passed, 0.97 s**. The chain stopped there (`set -e`), so the full riscv64 suite ran a second time: **190 passed / 0 failed / 6 ignored**, identical to the M0 baseline.
3. `ROSX_ARCH=riscv32 ROSX_KERNEL_ELF=$PWD/target/rosx-riscv32/release/riscv32 cargo test -p tests-integration -- --test-threads=1` — **190 passed / 0 failed / 6 ignored**, first run, no flake.

What it proves: the shared `cpu` and `trap` modules boot both widths — the `#[unsafe(no_mangle)]` `trap_dispatch` in the library links against each port's `trap.S` and dispatches every trap class the suites exercise (ebreak syscalls, the timer arm, PLIC external interrupts), the shared `setup()` arms the tick, and the `usize`-wide context frame matches each `context_switching.S`. No integration case moved against the M0 baseline. The waitset flake is the input-stall family of `docs/todo/riscv-input-stall-flake.md` (this step initially called it the first-boot-after-rebuild shape; the PR review corrected that — sighting eleven in the todo): the boot had finished, the transcript ended at a partial echo, and the timer path it exercises passed on the rerun and in both full runs.

Not run: the x86 and psx suites (no x86 or psx code path touched); `cargo xtask check` covers their host surfaces.

### M4 — move the boot sequence

M3's commit is `9185ebaf`.

Edits:

- New module `boot` in `riscv-generic-kernel`:
  - `memory_blocks(tree, image_end)` — host-testable (no cfg gate): the RAM top comes from `riscv_generic::memmap::ram_top` on both widths. That is identical to riscv32's current computation and identical to riscv64's plain `start + size` sum for every FDT value that does not overflow; on overflow it saturates instead of wrapping — the only behaviour delta, unreachable on virt's flat maps. `image_end` is a `usize` parameter so the host tests pin the layout without a linker symbol; each port passes `addr_of!(kernel_phys_end)`.
  - `kernel_main<P: Platform>(init_interrupts: fn(u64), image_end, hartid, fdt_ptr) -> !` — RISC-V-only via the crate's cfg gate: the old port `kernel_main` body verbatim, with `Kernel::new::<P>()` and the port's `interrupts::init` passed in as a function pointer. `SbiConsole`, `INIT_ARGV`, `boot_input`, `fdt_blob` and `window_at` move here unchanged from the ports.
  - Three host tests over the committed FDT fixtures (`riscv-generic/tests/fixtures/virt-128M.dtb` and `virt-128M-initrd.dtb`): a kernel end inside RAM yields one free span up to the RAM top; the initrd becomes a Held block between two free spans; a kernel end below RAM starts the free span at the RAM start.
- Each port's `main.rs` shrinks to: the `Platform` impl, the three `global_asm!` lines (`boot.S`, `context_switching.S`, `trap.S`), the panic handler, and a `kernel_main` that takes `addr_of!(kernel_phys_end)` as `image_end` and calls `boot::kernel_main::<Port>(interrupts::init, ...)`. The `unsafe extern "C" { static kernel_phys_end }` declaration stays in each port — the linker script owns the symbol.
- The crate gains `extern crate alloc`: the shared `kernel_main` uses `INIT_ARGV.to_vec()` (the host tests linked std either way).

Unsafe record (`new-unsafe.sh --block main`, whole-plan diff: added 11, removed 27; the four `trap.rs` lines were recorded under M3):

- `arch/riscv/riscv-generic-kernel/src/boot.rs:125` — the initrd ROM window: firmware-held RAM dereferenced as a slice after validation; the firmware never reclaims it.
- `arch/riscv/riscv-generic-kernel/src/boot.rs:171` — the `unsafe fn window_at` declaration: the safety contract (callers take start/len from the FDT) lives on the fn.
- `arch/riscv/riscv-generic-kernel/src/boot.rs:172` — the raw slice construction over firmware-held RAM; the only way to read what the firmware placed.
- `arch/riscv/riscv-generic-kernel/src/boot.rs:177` — the FDT header read (8 bytes) to get the declared total size before reading the blob.
- `arch/riscv/riscv-generic-kernel/src/boot.rs:180` — the FDT blob read at the size the header declared.
- `arch/riscv/riscv64/src/main.rs:44` and `arch/riscv/riscv32/src/main.rs:44` — `#[unsafe(no_mangle)]` on `kernel_main`: the ABI name `boot.S` branches to; moved verbatim from the ports (their old copies count in the removed side).

The ratchet: shared 11 -> 16, riscv32 7 -> 2, riscv64 7 -> 2; the three-crate total falls 25 -> 20 (dedup of the two port copies). Each port keeps exactly two unsafe tokens: the `kernel_phys_end` extern declaration and the `no_mangle` export. `cargo xtask check-style --update-baseline --allow-increase "<reason>"` recorded `docs/decisions/gate-baseline-unsafe-raised-2026-12-27-3.md`.

Gate (RISC-V gate):

1. `cargo test -p riscv-generic-kernel` — 6 host tests (3 clock + 3 boot), all green.
2. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m4-check cargo xtask check` — **PASS**, exit=0, head `9185ebafe019`, 38 s, DIRTY-TREE (the gate ran on the working tree this commit captures; the commit's pre-commit hook re-ran the full gate green on the committed content).
3. First riscv64 run: every target passed except `mmio_probe::the_pooled_range_held_by_a_driver_answers_busy_on_x86`, which timed out after 60 s waiting for the pool-refusal needle; the captured tail showed only a partial echo of the sent `mmio 0x1f0 0x8` line and the harness's QEMU register dump showed a healthy S-mode kernel serving a timer interrupt (`scause 0x80000005`). Single-target rerun of the same kernel: **3 passed, 1.95 s**. The chain stopped there (`set -e`), so both suites ran a second time: results below.
4. Second riscv64 run (the `set -e` chain had stopped at the failed target): **190 passed / 0 failed / 6 ignored**, identical to the M0 baseline, `mmio_probe` included.
5. `ROSX_ARCH=riscv32 ROSX_KERNEL_ELF=$PWD/target/rosx-riscv32/release/riscv32 cargo test -p tests-integration -- --test-threads=1` — **190 passed / 0 failed / 6 ignored**, first run, no flake.

What it proves: the shared boot path initialises both widths — the FDT intake, the `memory_blocks` layout (pinned on the host against the committed fixtures and on the target by every case that boots), the ROM registration and the `kernel_main` sequence — and the slimmer port `main.rs` files still hand the linker's `kernel_phys_end` to the shared code as a number. No integration case moved against the M0 baseline. The mmio_probe failure is the input-stall family of `docs/todo/riscv-input-stall-flake.md` (this step initially called it the first-boot-after-rebuild shape; the PR review corrected that — sighting twelve in the todo): the kernel was healthy (the harness's own register dump shows it serving timer interrupts), the echo of the typed command had stalled, and the rerun passed in 1.95 s.

Not run: the x86 and psx suites (no x86 or psx code path touched); `cargo xtask check` covers their host surfaces.

### M5 — docs and records

M4's commit is `31ec5e7d`.

Edits (docs only; no code, no unsafe change):

- `AGENTS.md`: the platform status line now lists `riscv-generic-kernel` (the shared kernel crate both ports link) beside `riscv-generic`; the crate-convention paragraph carries the documented exception — RISC-V holds two shared crates split by who may link them, pointing at the new decision record.
- `docs/architecture/riscv64-virt.md`: the PLIC layout reference moves to `arch/riscv/riscv-generic-kernel/src/virt.rs`; the memory invariant names the shared `memory_blocks(tree, image_end)` (host-tested over the committed fixtures, `ram_top` clamp inert on riscv64) and the port passing `addr_of!(kernel_phys_end)` as a number; the tick invariant names the shared `Clock` (two `AtomicU32` words on both widths, the crate owns the one `CLOCK` instance); the boot chain describes the thin `main.rs` delegating to `boot::kernel_main::<Riscv64Platform>`; the machine-seams paragraph adds the kernel-side seams in `riscv-generic-kernel`.
- `docs/architecture/riscv32-virt.md`: the same five updates for this port — the hazard-root entry now names both `arch/riscv/riscv32/` and `arch/riscv/riscv-generic-kernel/`; the 64-bit state is the shared `Clock` (the port keeps no state of its own); the trap-frame invariant names the shared `TrapFrame` (32 `usize` slots) and `trap_dispatch`, with `FRAME_BYTES = 15 * size_of::<usize>()`; `Riscv32ElfArch` becomes the shared `RiscvElfArch` patching a `usize`; the baselines in the machine-seams paragraph are refreshed to riscv-generic-kernel 16, riscv32 2, riscv64 2.
- `docs/rationale/riscv-machine-seams.md`: retitled to the RISC-V machine seams (both widths); a new paragraph covers the kernel-side seams (trap-frame pointer from `trap.S`, the `sepc` instruction read, the `no_mangle` ABI names `trap_dispatch`/`kernel_main`, the `swap_context` extern, `wfi`); the invariants, what-breaks and evidence sections gain the matching entries, the evidence naming the `nm` proof and the 190/0/6 suite runs.
- Decision records: new `docs/decisions/riscv-generic-kernel-is-the-shared-kernel-crate.md` (the crate, the two-crate split, the alternatives, the consequences; `supersedes:` the copy-then-extract record — the gate parses that key as exactly one existing filename, so the body names the second superseded record too); `riscv32-copies-riscv64-before-extracting.md` and `riscv32-time-is-per-port-32-bit-atomics.md` set to `status: superseded` with their revisit-when pointing at the new record. `docs/todo/riscv-generic-extraction-after-riscv32.md` deleted — the commit that completes the work removes it.

Gate: `cargo xtask check` via `suite.sh m5-check` — **PASS**, exit=0, head `31ec5e7d6593`, 37 s, DIRTY-TREE (the gate ran on the working tree this commit captures; the commit's pre-commit hook re-ran the full gate green on the committed content). The first attempt failed at 0 s: the gate's record validator parses `supersedes:` as exactly one existing filename, and the record named two comma-separated — fixed before the commit by pointing the key at one record and naming both in the body.

## V — merge evidence

PASS verify exit=0 head=7c0609ec4570 seconds=1568

`bash .claude/skills/xtask-verify/scripts/suite.sh verify cargo xtask verify` on head `7c0609ec4570` (the M5 commit — no code changed after it): **PASS**, exit=0, 1568 s, clean tree, log `target/suite-logs/verify.log`. The verdict is read from the suite files (`verdict.sh verify`), not the command output.

What the run covered, per the log's stage lines: the gate, then build + integration for x86_64, x86_64-mmu, x86_32, riscv64, riscv32 and psx, then the boot test — "boot-test: 26 checkpoints, 0 failures, 0 skipped" and "verify: gate, build, integration on every arch, and boot-test all green". The riscv64 and riscv32 stages each ran the workspace unit tests plus the integration suite: **2951 passed / 0 failed / 6 ignored** per arch, zero `FAILED` lines; the riscv64 stage includes `a_waitset_wakes_on_two_timers_and_an_ipc_future_in_completion_order` and `pipes_cases_share_one_session` green.

No rerun was needed: the single verify run is the first full-arch evidence since M0, and no case failed in it. The plan's claims are now all settled by this run: the shared crate boots and runs both widths end to end, the `no_mangle` library seam works on the real machine (not just `nm`), and the extraction moved no integration case against the M0 baseline.

## Review fixes (2026-12-28)

The PR review (`rghisi`, 2026-12-27) raised eight required findings, one note and one question; the maintainer answered the question. All applied:

1. **Flake reclassification.** M0's `kstats_mem`, M3's `waitset_timer_order` and M4's `mmio_probe` are not the `xtask-verify` skill's slow-first-boot shape (`RESET FAILURE ... never ended at a prompt`); each had the family's signature — boot finished, prompt appeared, transcript ended at a partially echoed command. Sightings ten, eleven and twelve added to `docs/todo/riscv-input-stall-flake.md` (its trigger applies); the M0/M3/M4 gate entries and the M0 friction line reclassified; the PR body corrected. (The round-two entry below corrects the first half of this for M0: no record shows a partial echo there — its record is the timeout class and a healthy guest only.)
2. **The fence claim was false.** The `swap_context` `asm!` is `options(nomem, nostack, preserves_flags)`, sits only before the call, and `nomem` says the statement touches no memory — it is not a fence. The rationale now says what the statement is (a commented no-op tying the state register into a register); the M3 entry and the `-2` baseline record say "register-tying asm". Docs-only, as the review offered.
3. **`tail-calls` -> `calls`.** Both `trap.S` files `call trap_dispatch`, then restore the registers from the frame and run `sret`; the rationale invariant says so.
4. **"190/0/6 every run" was false.** The rationale's evidence now says each plan step *ends* at 190/0/6 per arch and names the three failed first runs.
5. **The unsafe total, one set of three crates.** `riscv-generic-kernel` + `riscv32` + `riscv64`: base 18 + 18 + 0 = 36, head 2 + 2 + 16 = 20. Fixed in the crate record, both M1 log entries (the old "45 -> 42" included `riscv-generic`'s 9) and the `-1` baseline record. The M3/M4 figures (33 -> 25 -> 20) already used this set.
6. **The rename todo named a module and a dependency that do not exist.** `riscv-generic` has no `ansi_input` module (`ansi-input` is a separate crate at the repository root); `tests-integration` does not depend on `riscv-generic`; `uartd` uses only `virt` from it. Fixed in the todo, the crate record and `AGENTS.md` line 12.
7. **Note — dead dependency.** After the extraction neither port references `riscv_generic::`; `riscv-generic` removed from both ports' `Cargo.toml` and the two arrows in `xtask/arch-rules.txt`. Both targets build clean without it.
8. **Stale paths.** `docs/rationale/rom-map-release.md` now names `arch/riscv/riscv-generic-kernel/src/boot.rs` for the `free_spans` walk; `docs/todo/riscv-input-stall-flake.md` now names `arch/riscv/riscv-generic-kernel/src/trap.rs` for `CAUSE_S_TIMER`.
9. **The PR body's two false statements.** Host tests: not six at every step — none at M1, three from M2, six from M4. Flakes: three, not two. Corrected in the PR body.

Question — the two byte-identical `interrupts.rs` files: the maintainer chose to move to the shared crate. `init` and `timer_handler` now live in the new `riscv_generic_kernel::timer` module (RISC-V-gated like `cpu` and `trap`, since it names `trap::TIMER_IRQ`); `boot::kernel_main` lost its `init_interrupts: fn(u64)` parameter and calls `timer::init(timebase)` directly; both ports' `interrupts.rs` are deleted. The plan's M3 design ("each port keeps only `init` + `timer_handler`") is superseded by this answer; both virt docs' boot chains name the shared wiring.

Unsafe: no change — the timer module is pure safe Rust; the baseline keys are untouched by this round.

Gate on the fix tree: `suite.sh review-check cargo xtask check` — **PASS**, exit=0, head `e4a06dfb3171`, 39 s, DIRTY-TREE (the working tree this commit captures); `cargo test -p riscv-generic-kernel` — 6/6. Both integration suites on the rebuilt release kernels: riscv64 **190/0/6** and riscv32 **190/0/6**, first run each, no flake — identical to the M0 baseline.

Verify on the fix head:

PASS verify-fixes exit=0 head=dd7dbea69289 seconds=1441

`bash .claude/skills/xtask-verify/scripts/suite.sh verify-fixes cargo xtask verify` on head `dd7dbea69289` (the review-fix commit): **PASS**, exit=0, 1441 s, clean tree, log `target/suite-logs/verify-fixes.log`. Stages per the log: the gate; build + integration on x86_64, x86_64-mmu, x86_32, riscv64, riscv32 and psx; boot-test — "26 checkpoints, 0 failures, 0 skipped" and "verify: gate, build, integration on every arch, and boot-test all green". The riscv64 and riscv32 stages each ran 2951 passed / 0 failed / 6 ignored, zero FAILED lines, no flake and no rerun. This run is the merge evidence for the PR head; the `7c0609ec` run above remains the plan's V-step evidence (the review fixes touched `xtask/` and the dependency graph, which voids it as evidence for the new head).

### Review round two (2026-12-28, on `dd7dbea6`/`0511dbec`)

1. **The barrier claim, one line left.** `docs/architecture/riscv64-virt.md`'s machine-seams paragraph still listed "the `swap_context` barrier"; removed (it now reads "the `swap_context` extern and `wfi`"). The M5 entry above carried the same wording ("extern + barrier") and was corrected for consistency; the PR body's "barrier asm" became "register-tying asm".
2. **The M0 echo evidence — the question was right.** No record shows a partial echo for the M0 `kstats_mem` failure. The record shows the timeout (30 s waiting for `uptime:` after the test's prompt wait passed) and a healthy register dump; the transcript tail was not recorded in this log. The failed run was by hand, outside `suite.sh` — step 1 of the M0 gate wrote `target/suite-logs/m0-check.log`, and the failed run was step 3 — and although the harness's timeout message carries the output tail, this entry quoted only the timeout line, so the tail is gone with that run's output. Fixed: sighting ten now states exactly what the record shows (the timeout class; the family's dropped-Enter mechanism fits but is unproven), the preamble and closing paragraph distinguish the two on-tape sightings (M3, M4) from this one, and this log's M0 entry says the same.
3. **The rationale said too much.** "Nothing is ordered around the call" is replaced with "the `asm!` statement itself orders nothing" — the `extern "C"` call has no `nomem`, so the compiler must assume it touches memory.
4. **The PR body's unsafe line numbers were stale.** `new-unsafe.sh --block origin/main` re-run on the fix head: boot.rs 124/170/171/176/179, trap.rs 34/36/43/55 (unchanged), each port's main.rs 42. The body now carries these. This log's M3/M4 entries keep the numbers as of their steps, which were correct when written.

No code change in this round: the commits touch docs and plans only, so the `dd7dbea6` verify verdict stands for the code (the skill's invalidation rule names `xtask/` and kernel changes); the pre-commit hook re-runs the gate on the committed content.

### Review rounds three and four (2026-12-28, on `25b7b82d`)

1. **Required — the CI riscv32 failure had no record.** Attempt 1 of run `52333906537` on head `25b7b82d` failed in job `161859704672` (`Integration Tests (riscv32)`) at `kstats_mem::repeated_mem_runs_report_stable_used_bytes` — the same test file as sighting ten — timing out after 30 s waiting for `uptime:` after mark 3641; the captured output tail was `m me` and the register dump showed `scause 0x80000005`, the supervisor timer interrupt. The same job passed at `0511dbec`, and `25b7b82d` changes only `docs/` and `plans/`, so the todo's trigger applies. Attempt 2 (job `161867107667`) passed on the same head — the rerun the third round asked for was already complete; the failure is intermittent and the cause is not confirmed. Added as sighting thirteen in `docs/todo/riscv-input-stall-flake.md` (the first riscv32 sighting; the todo's trigger line now names it), and both attempts are named in the PR body's `Verification`.
2. **The dropped-Enter conclusion said too much — and round five showed the correction was wrong for riscv.** The round-three note claimed `send_line` waits for each character's echo before it sends Enter, so a dropped Enter leaves the complete line in the shell; on the riscv ports it does not — `tests-integration/src/console/uart.rs` returns `Delivery::Direct` for `UartKeys`, and `send_key_acked` then only sends (`tests-integration/src/console/io.rs`). The harness writes `m`, `e`, `m` and Enter without a wait, so the guest can lose any of them, and a garbled tail does not argue against input loss. Round five removed the echo claim from sighting ten, from sighting thirteen and from this entry; the todo's original lines 21–22 stay unchanged, as the round's note asked — but this entry first called them the x86 ports' account, and round six corrected that: they describe the riscv64 sighting that opened the file, and the echo-ack sentence is wrong for them, because riscv64 uses `Delivery::Direct` since `ca6f913`, the port commit that introduced it.
3. **"That run predates the suite logs" was wrong.** Step 1 of the M0 gate wrote `target/suite-logs/m0-check.log`; the failed run was step 3, by hand and outside `suite.sh`. The round-two entry now says the run was by hand and that this log did not record the tail — the harness's timeout message carries the output tail, but the entry quoted only the timeout line. The M0 gate entry's "no transcript tail was captured" became "no transcript tail was recorded in this log", and sighting ten's "was captured" became "was recorded", for consistency.
4. **Item 1 of the round-one fixes contradicted the round-two entry.** It still said all three failures ended at a partially echoed command; it now carries a pointer to the round-two entry correcting that for M0.

No code change in these rounds either: docs and plans only, so the `dd7dbea6` verify verdict stands for the code; the pre-commit hook re-runs the gate on the committed content.

### Review round five (2026-12-28, on `2181e12b`)

1. **Required — the echo-ack claim is wrong for the riscv ports; the round-three note said the opposite and this branch copied it.** `tests-integration/src/console/uart.rs` returns `Delivery::Direct` for `UartKeys`, and `send_key_acked` then only sends (`tests-integration/src/console/io.rs`): on the riscv ports `send_line` waits for no echo, so the harness writes `m`, `e`, `m` and Enter without a wait and the guest can lose any of them — a garbled tail does not argue against input loss. The echo claim is removed from sighting ten (which now states the riscv behavior: no wait at all, any character or the Enter can be lost) and from sighting thirteen (whose `m me` tail no longer argues against input loss), and item 2 above is corrected. The todo's original lines describing `send_line`'s echo-acks stay: they are the x86-port account, where the sentence is correct, and this PR does not change them.
2. **Required — sighting thirteen is not the same test case as the tenth.** The tenth is `load_run_kill_cycles_do_not_erode_used_memory`; the thirteenth is `repeated_mem_runs_report_stable_used_bytes`. Both are in `kstats_mem.rs`, so sighting thirteen and item 1 above now say "the same test file".

Docs and plans only again: the `dd7dbea6` verify verdict stands for the code; the pre-commit hook re-runs the gate on the committed content.

### CI sighting during round five (2026-12-28, on `b469007d`)

CI at `b469007d` failed on its first attempt: `Integration Tests (riscv64)` (run `52368425037`, job `161978010038`) timed out after 180 s at `ipc_vfs::shell_vfs_filesystem_roundtrip` waiting for `vfs done`; the transcript ended at `rose> vf` — the family's original signature, the same tail as the sighting that opened the todo. The tail agrees with input loss and also with an output stall: the harness wrote `v`, `f`, `s` and Enter without waiting, and the echo stops after `f` — either `s` was lost on the way in, or it arrived and its echo was lost on the way back; a lost echo is not input loss. (Round six corrected this entry's first account, which called the tail direct evidence of input loss and the opening sighting x86-era.) The head changes only docs and plans, and the rerun of the failed job passed on the same head. Recorded as sighting fourteen in the todo; both attempts are named in the PR body's `Verification`.

### CI sighting after round five (2026-12-28, on `b5cfa2b5`)

CI at `b5cfa2b5` failed on its first attempt too: `Integration Tests (riscv32)` (run `52370497409`, job `161985141484`) failed at `ipc_random::shell_random_capability_ipc_roundtrip`, and the job log gives `finished in 480.52s`: `start_service` makes 5 attempts of 60 s each and the test then waits 180 s — the sum is 480 s — so `/srv/randomd` never reported ready, and the stall starts at or before the first command after boot, the family's shared trait. The test then sent `random` and timed out with a completely empty output tail. This is not the fifth sighting's shape (that one's service had already run), and the sixth sighting's harness race does not apply: the test takes its mark before it sends `random`, and `run_command` keeps one mark for all attempts. The empty tail agrees with input loss and also with an output stall; the tail alone cannot tell. The head changes only docs and plans, and the rerun of the failed job passed on the same head. Recorded as sighting fifteen in the todo; both attempts are named in the PR body's `Verification`. (Round six corrected this entry's first account, which called it the fifth sighting's shape and claimed the record did not show whether randomd came up — the 480.52 s runtime shows it never did.)

### A/B run for the round-six review question (2026-12-28)

The round-six review asked whether the maintainer wants an A/B run of `main` against this head before the merge: the todo records six family failures during the PR (including the first two riscv32 sightings), this PR moves the riscv32 clock, trap and boot code, and one riscv64 failure (M0) happened on the unchanged tree — no run compared the two trees' failure rates, so the facts do not show a cause. The maintainer said yes.

Design: `main` @ `5e25910f` in a dedicated worktree against this head @ `13f8df1b`; the harness and runner sources are identical between the trees (the diff touches only `arch/riscv/*`, docs, xtask, plans), the two `rom.img` files are byte-identical, the lockfile differs only by the new crate, and both trees use the same QEMU 10.2.1 and the same rustc — so the kernel binary is the only intended variable. Each run is a fresh `cargo test -p tests-integration --test-threads=1` with an absolute `ROSX_KERNEL_ELF`; the harnesses are warmed before round 1; runs alternate between the trees within each round.

Results — 41 riscv suite runs (the per-run table follows the bullets; the raw run logs stay on the machine that ran them, so the table is the record):

- Original 5 rounds (20 runs): main riscv64 0 failures (37–39 s each), head riscv64 **4 failures** (rounds 1–4, 79–88 s each; round 5 passed), main riscv32 0, head riscv32 0. The four head failures are the family: `the_pooled_range_held_by_a_driver_answers_busy_on_x86` twice, `io_acquire_answers_with_the_platforms_true_refusal` and `b2_bench_completes_a_thousand_nowait_reads` once each — 60 s timeouts on the input-driven needle with garbled echo tails (` mm`, `m ip`, ` mmi`, `mm`, in round order), all at transcript mark ~3800.
- The failures did not reproduce in any later configuration: a 2×2 cross (head kernel through main's harness; main kernel through head's harness — 10 runs, 0 failures), a recell of the exact failing configuration (head harness + head kernel — 5 runs, 0 failures), and a replication of the original alternating order (6 runs) — in which the failure moved to the other tree: main's round 2 failed in `ipc_random::shell_random_capability_ipc_roundtrip` with the fifteenth sighting's exact signature (480.63 s, empty tail). That main-tree failure is recorded in the todo; round seven renumbered the run's five family failures — the four head failures of the first block and this one — as sightings sixteen to twenty in occurrence order, because the todo at first recorded only the main failure (then as the sixteenth).
- Ruled out along the way: ROM differences (byte-identical), dependency/lockfile shifts (only the new crate), toolchain (identical rustc in both binaries' `.comment`), QEMU (same binary from PATH), leaked VMs (none; the host logged no warning in the window).
- Not ruled out (corrected in review round nine): the two trees' harness binaries differ in ~2% of `.text` bytes with identical symbol tables — the harness source is identical between the trees, so the difference is build-time variation. The earlier claim that the stale-binary hypothesis died with the cross is retracted: the failing configuration (head harness, head kernel) also passed 5 of 5 in the recell, and every configuration passed in the later windows, so no later run separates one factor from another — the harness build difference stays unruled-out as a factor.

Per-run table — `orig` = the original 5 alternating rounds; `crossA` = main's harness with the head kernel; `crossB` = head's harness with the main kernel; `recell` = the original failing configuration (head harness, head kernel) recelled; `alt` = the replication of the original alternating order:

| block | run | tree | kernel | width | result | duration |
| --- | --- | --- | --- | --- | --- | --- |
| orig | 1 | main | main | riscv64 | pass | 39s |
| orig | 1 | head | head | riscv64 | FAIL | 87s |
| orig | 1 | main | main | riscv32 | pass | 37s |
| orig | 1 | head | head | riscv32 | pass | 38s |
| orig | 2 | main | main | riscv64 | pass | 37s |
| orig | 2 | head | head | riscv64 | FAIL | 79s |
| orig | 2 | main | main | riscv32 | pass | 38s |
| orig | 2 | head | head | riscv32 | pass | 37s |
| orig | 3 | main | main | riscv64 | pass | 37s |
| orig | 3 | head | head | riscv64 | FAIL | 88s |
| orig | 3 | main | main | riscv32 | pass | 37s |
| orig | 3 | head | head | riscv32 | pass | 37s |
| orig | 4 | main | main | riscv64 | pass | 38s |
| orig | 4 | head | head | riscv64 | FAIL | 87s |
| orig | 4 | main | main | riscv32 | pass | 37s |
| orig | 4 | head | head | riscv32 | pass | 37s |
| orig | 5 | main | main | riscv64 | pass | 37s |
| orig | 5 | head | head | riscv64 | pass | 38s |
| orig | 5 | main | main | riscv32 | pass | 37s |
| orig | 5 | head | head | riscv32 | pass | 38s |
| crossA | r1 | main | head | riscv64 | pass | 37s |
| crossB | r1 | head | main | riscv64 | pass | 37s |
| crossA | r2 | main | head | riscv64 | pass | 38s |
| crossB | r2 | head | main | riscv64 | pass | 37s |
| crossA | r3 | main | head | riscv64 | pass | 37s |
| crossB | r3 | head | main | riscv64 | pass | 39s |
| crossA | r4 | main | head | riscv64 | pass | 38s |
| crossB | r4 | head | main | riscv64 | pass | 38s |
| crossA | r5 | main | head | riscv64 | pass | 37s |
| crossB | r5 | head | main | riscv64 | pass | 37s |
| recell | r1 | head | head | riscv64 | pass | 37s |
| recell | r2 | head | head | riscv64 | pass | 37s |
| recell | r3 | head | head | riscv64 | pass | 38s |
| recell | r4 | head | head | riscv64 | pass | 37s |
| recell | r5 | head | head | riscv64 | pass | 37s |
| alt | r1 | main | main | riscv64 | pass | 38s |
| alt | r1 | head | head | riscv64 | pass | 37s |
| alt | r2 | main | main | riscv64 | FAIL | 502s |
| alt | r2 | head | head | riscv64 | pass | 37s |
| alt | r3 | main | main | riscv64 | pass | 38s |
| alt | r3 | head | head | riscv64 | pass | 37s |

Conclusion, corrected in review round seven: the first block shows a difference — `head` failed 4 of its 5 riscv64 runs and `main` 0 of 5, alternating within the same window, so the failures do not cluster by time alone. No later configuration reproduced it. The 15 runs after the first block are a 10-run cross — 5 with the head kernel through main's harness, 5 with the main kernel through head's harness — and a 5-run recell of the original failing configuration; all 15 passed. The 6-run replication then moved the failure to the other tree: one `ipc_random` case on main. No case failed on both trees in this run: the mmio and b2_bench cases failed on head only, `ipc_random` on main only. The cause stays open in both directions, and the A/B does not clear this PR. The family was already known without this PR's changes — sightings one to nine predate the PR, and the tenth ran at `405c9323`, whose code differs from `5e25910f` only in two plan files and one todo file — so the todo's position stands unchanged.

### Extended A/B run — round-seven instruction (2026-12-29)

Round seven's review: the A/B does not show a cause and does not clear this PR; to settle the question, run more alternating `riscv64` rounds of the two trees, with the number of rounds and the decision rule set before the first run. This section is committed before round 1 starts, and the rule below is fixed — it is not tuned after any run.

Pre-committed design: 10 alternating rounds, riscv64 only — each round runs `main` then `head`, each a fresh `cargo test -p tests-integration -- --test-threads=1` with an absolute `ROSX_KERNEL_ELF`, the same two trees, harnesses, ROM and toolchain as the original A/B; 20 runs.

Pre-committed decision rule: the run measures reproduction, not cause. The tree difference reproduces in the extended window if one tree fails at least 2 of its 10 runs and the other tree fails none; every other outcome — failures on both trees, one apiece, or none at all — does not reproduce a tree-specific difference at this sample size. Either outcome is recorded as it stands: the todo's trigger is unaffected, and a clean window does not clear the PR.

Results (appended after the run; the design and the rule above were committed in `95d21b3b` before round 1): 20 runs, riscv64 throughout — main 1 failure (round 10, 55 s), head 1 failure (round 6, 684 s), the other 18 passed (37–38 s each).

| round | tree | result | duration |
| --- | --- | --- | --- |
| 1 | main | pass | 38s |
| 1 | head | pass | 38s |
| 2 | main | pass | 37s |
| 2 | head | pass | 37s |
| 3 | main | pass | 37s |
| 3 | head | pass | 37s |
| 4 | main | pass | 37s |
| 4 | head | pass | 37s |
| 5 | main | pass | 37s |
| 5 | head | pass | 37s |
| 6 | main | pass | 37s |
| 6 | head | FAIL | 684s |
| 7 | main | pass | 37s |
| 7 | head | pass | 37s |
| 8 | main | pass | 37s |
| 8 | head | pass | 37s |
| 9 | main | pass | 37s |
| 9 | head | pass | 37s |
| 10 | main | FAIL | 55s |
| 10 | head | pass | 38s |

Verdict against the pre-committed rule: one failure per tree, in different rounds and different cases — the rule's non-reproduction outcome. The tree difference did not reproduce in the extended window. The head failure is `ipc_wake_latency`'s `parked_services_run_before_the_waking_burst_completes` — `burst never completed within 60s` with a completely empty captured window, 660.62 s: the boot wait passed and each `start_service` retries 5×60 s, so the 600 s before the burst fits both services burning their full attempt budget without their ready needles arriving (the tape does not decompose the phases) — the stall starts at or before the first command after boot; this panic path captures no register dump. Recorded as sighting twenty-one in the todo. The main failure is `kstats_mem`'s `repeated_mem_runs_report_stable_used_bytes` — the thirteenth's case — a 30 s timeout waiting for `uptime:` after mark 3803, tail `me`, `pc`/`sepc` at `Riscv64Cpu::halt + 4`, `scause` the supervisor timer. Recorded as sighting twenty-two. The cause stays open, the todo's trigger is unaffected, and per the pre-committed rule a window without a reproduced difference does not clear the PR.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | riscv64 kstats_mem input-stall-family flake (initially called a slow-first-boot flake; the PR review reclassified it, sighting ten in docs/todo/riscv-input-stall-flake.md) failed the first integration run; single-target rerun passed and the full-suite second run was clean | ENV-TRAP | one target rerun plus one full-suite rerun because the set -e chain stopped at the failed target
M1 | three new files were written without final newlines; check-style caught them on the first run | ENV-TRAP | one extra check-style iteration (seconds)
M3 | riscv64 waitset_timer_order timed out on the first run after the rebuild; the single-target rerun passed in 0.97 s and both full runs were clean | ENV-TRAP | one target rerun plus one full-suite rerun (the set -e chain stopped at the failed target)
M4 | riscv64 mmio_probe (the_pooled_range_held_by_a_driver_answers_busy_on_x86) timed out on the first run after the rebuild; the single-target rerun passed 3/3 in 1.95 s and the full rerun was clean | ENV-TRAP | one target rerun plus one full-suite rerun (the set -e chain stopped at the failed target)
Review R3 | CI riscv32 repeated_mem_runs_report_stable_used_bytes timed out on attempt 1 of run 52333906537 at head 25b7b82d (input-stall family, sighting thirteen in docs/todo/riscv-input-stall-flake.md — the first riscv32 sighting); attempt 2 passed on the same head | ENV-TRAP | one CI attempt rerun; the failure stayed unattributed between the input path and the harness races
Review R5 | CI riscv64 shell_vfs_filesystem_roundtrip timed out on attempt 1 of run 52368425037 at head b469007d (input-stall family, sighting fourteen — the original "rose> vf" tail, on CI); the rerun of the failed job passed on the same head | ENV-TRAP | one CI rerun; the cause stays unconfirmed
Review R5b | CI riscv32 shell_random_capability_ipc_roundtrip failed on attempt 1 of run 52370497409 at head b5cfa2b5 (input-stall family, sighting fifteen — the 480.52 s runtime locates the stall at or before the first command after boot; the fifth sighting's shape and the sixth's harness race both do not apply); the rerun of the failed job passed on the same head | ENV-TRAP | one CI rerun; the empty tail stays unattributed between input loss and output stall
A/B | the 41-run A/B for the round-six question surfaced five family failures (four in one head window, one on main later); the first block's head-vs-main difference did not reproduce in later runs and the cause stays open | ENV-TRAP | ~45 min of suite time
Extended A/B | the pre-committed 20-run extended A/B (round seven) landed on the rule's non-reproduction outcome — one family failure per tree (head round 6: `ipc_wake_latency`, empty window, no register dump; main round 10: `kstats_mem`, the thirteenth's case) | ENV-TRAP | ~24 min of suite time; sightings twenty-one and twenty-two recorded; the cause stays unconfirmed
