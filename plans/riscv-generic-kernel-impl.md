# RISC-V shared kernel code — implementation evidence log

Parent document: `plans/riscv-generic-kernel.md`. Base: `main@b6f42f3`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.
- M1: the shared `elf_arch` patches a `usize` and names the type `RiscvElfArch`, as the plan's Design table says; `fence.i` is gated `#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]` so the crate builds for the host. The plan expected a decision record per step that moves `unsafe`; `new-unsafe.sh --block main` reports 0 added / 3 removed lines — a pure move plus the dedup of the two port copies — so the record `docs/decisions/gate-baseline-unsafe-raised-2026-12-27.md` says "move, not a raise" (the new crate's path key reads as 0 -> 3 only because the ratchet is path-keyed; the ports drop 18 -> 15 each and the three-crate total falls 45 -> 42).
- M2: each port keeps its `Clock` instance as a port-owned `pub static CLOCK` in `interrupts.rs`; the shared crate holds the type and the arithmetic, not the instance. Reason: the port owns its clock's lifetime (it is initialised from the FDT at boot), and this continues the tick pattern "the port holds the state, the shared crate holds the math". M3 may need the instance reachable from the shared `cpu` module; if so, the static moves into the crate and this decision is revisited there.

## Milestones

### M0 — pin the behaviour

No code change; the port code is assembly and hardware glue, so the integration suites are the characterisation tests. Head `405c9323` (branch merge of `main@5e25910f` into the plan branch), tree clean.

Gate, in order:

1. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check cargo xtask check` — **PASS**, exit=0, head `405c932312e9`, 252 s (`target/suite-logs/m0-check.log`). The gate is green on the unchanged tree.
2. `cargo xtask build riscv64` — built `target/rosx-riscv64/release/riscv64`.
3. `ROSX_ARCH=riscv64 ROSX_KERNEL_ELF=$PWD/target/rosx-riscv64/release/riscv64 cargo test -p tests-integration -- --test-threads=1` — first run FAILED at one target: `kstats_mem::load_run_kill_cycles_do_not_erode_used_memory`, `timed out after 30s waiting for output containing "uptime:"`. The QEMU register dump showed a healthy supervisor-timer trap, not a crash: the catalogued slow-first-boot-after-rebuild shape (`xtask-verify` skill). Single-target rerun of the same kernel: **2 passed / 0 failed, 1.50 s**. Full-suite second run: **190 passed / 0 failed / 6 ignored**. The flake is the first boot only; the second run is the verdict.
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

Unsafe record: `new-unsafe.sh --block main` reports **0 added, 3 removed** lines — a pure move plus the dedup of the two port copies; `new-unsafe.sh --check plans/riscv-generic-kernel-impl.md main` exits 0. The ratchet is path-keyed, so the new crate reads as 0 -> 3: `cargo xtask check-style --update-baseline --allow-increase "<move, not a raise: ...>"` recorded `docs/decisions/gate-baseline-unsafe-raised-2026-12-27.md` and rewrote the baseline (riscv32 18 -> 15, riscv64 18 -> 15, new key 3; the three-crate total falls 45 -> 42). No new unsafe code exists.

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

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | riscv64 kstats_mem slow-first-boot flake failed the first integration run; single-target rerun passed and the full-suite second run was clean | ENV-TRAP | one target rerun plus one full-suite rerun because the set -e chain stopped at the failed target
M1 | three new files were written without final newlines; check-style caught them on the first run | ENV-TRAP | one extra check-style iteration (seconds)
