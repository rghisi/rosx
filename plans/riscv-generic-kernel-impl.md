# RISC-V shared kernel code — implementation evidence log

Parent document: `plans/riscv-generic-kernel.md`. Base: `main@b6f42f3`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Each choice the plan left open, and each deviation from the plan, with the reason.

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

## V — merge evidence

Suite name, head SHA, exit code and elapsed seconds, from the `xtask-verify` verdict.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | riscv64 kstats_mem slow-first-boot flake failed the first integration run; single-target rerun passed and the full-suite second run was clean | ENV-TRAP | one target rerun plus one full-suite rerun because the set -e chain stopped at the failed target
