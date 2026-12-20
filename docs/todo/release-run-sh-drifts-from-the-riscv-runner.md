---
priority: low
date: 2026-12-20
trigger: the next change to the riscv64 QEMU command in arch/riscv/riscv-runner
---

# The release `run.sh` copies the riscv-runner QEMU command

The riscv64 release tarball ships a `run.sh` whose QEMU command line is copied by hand from `arch/riscv/riscv-runner`. A change to the runner's flags does not change the script, and nothing fails when they drift.

Done when: a check (in `cargo xtask check` or a runner unit test) compares the script's flags with the runner's command, or the script is generated from the runner.

Planned in `plans/release-assets-all-ports.md` as out of scope.
