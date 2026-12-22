---
priority: low
date: 2026-12-21
trigger: the next by-hand riscv64 integration run that needs ROSX_KERNEL_ELF
---

# by-hand-env.sh does not cover riscv64

`.claude/skills/qemu-integration-debugging/scripts/by-hand-env.sh` accepts only `x86_64|x86_32` and parses the x86-runner's facts. The riscv64 kernel path (`target/rosx-riscv64/release/riscv64`, per `RISCV64_FACTS` in `arch/riscv/riscv-runner`) had to be derived by hand for M1 of `plans/riscv-help-coverage.md` (friction log there). Extend the script to riscv64: the same `target/<kernel_dir_name>/<profile>/<kernel_binary>` rule, no boot-chain files (the port chain-boots nothing), and the runner derives the ROM from the kernel path.
