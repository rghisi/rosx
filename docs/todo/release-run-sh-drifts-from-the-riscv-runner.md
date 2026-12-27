---
priority: low
date: 2026-12-20
trigger: a change to the riscv64 QEMU command in arch/riscv/riscv-runner, or a report that the release tarball's run.sh does not boot
---

# The release run.sh scripts copy the runner's QEMU command

`.github/riscv64-run.sh` and `.github/riscv32-run.sh` each carry a copy of the pinned `virt` command from `arch/riscv/riscv-runner/src/lib.rs` (`emulator_command`). The copies are deliberate — the release tarballs must boot with nothing but QEMU and the tarball itself — but nothing checks the copies stay equal to the runner (and, for the two templates, equal to each other beyond the width-specific binary and `-cpu` values). Default until then: each script names its source file, and a change to the runner is a known edit to both templates. A drift check (a test comparing the flags, or generating the templates from the runner) was left out of scope of `plans/release-assets-all-ports.md` and of `plans/riscv32-virt-port.md` M3.
