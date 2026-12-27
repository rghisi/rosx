# RISC-V shared kernel code — implementation evidence log

Parent document: `plans/riscv-generic-kernel.md`. Base: `main@b6f42f3`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.
- M1: the shared `elf_arch` patches a `usize` and names the type `RiscvElfArch`, as the plan's Design table says; `fence.i` is gated `#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]` so the crate builds for the host. The plan expected a decision record per step that moves `unsafe`; `new-unsafe.sh --block main` reports 0 added / 3 removed lines — a pure move plus the dedup of the two port copies — so the record `docs/decisions/gate-baseline-unsafe-raised-2026-12-27.md` says "move, not a raise" (the new crate's path key reads as 0 -> 3 only because the ratchet is path-keyed; the ports drop 18 -> 15 each and the three-crate total falls 45 -> 42).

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

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | riscv64 kstats_mem slow-first-boot flake failed the first integration run; single-target rerun passed and the full-suite second run was clean | ENV-TRAP | one target rerun plus one full-suite rerun because the set -e chain stopped at the failed target
M1 | three new files were written without final newlines; check-style caught them on the first run | ENV-TRAP | one extra check-style iteration (seconds)
