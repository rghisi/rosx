---
priority: low
date: 2026-12-20
trigger: a change to the riscv64 QEMU command in arch/riscv/riscv-runner, or a report that the release tarball's run.sh does not boot
---

# The release run.sh copies the runner's QEMU command

`.github/riscv64-run.sh` carries a copy of the pinned `virt` command from `arch/riscv/riscv-runner/src/lib.rs` (`qemu_command`). The copy is deliberate — the release tarball must boot with nothing but QEMU and the tarball itself — but nothing checks the two stay equal. Default until then: the script names its source file, and a change to the runner is a known edit to the template. A drift check (a test comparing the flags, or generating the template from the runner) was left out of scope of `plans/release-assets-all-ports.md`.
