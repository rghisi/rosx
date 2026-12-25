#!/bin/bash
# Boot the RosX riscv32 kernel under QEMU virt. The kernel ELF (riscv32) and
# the ROM image (rom.img) beside this script are the whole boot medium: there
# is no boot disk, and QEMU's virt machine loads OpenSBI itself.
#
# The QEMU command is copied from arch/riscv/riscv-runner/src/lib.rs, the
# single authority on it — a change there is a known edit here (drift check:
# docs/todo/release-run-sh-drifts-from-the-riscv-runner.md). Extra arguments
# are appended last, so the user can add -accel or -m.
set -eu
dir="$(cd "$(dirname "$0")" && pwd)"
exec qemu-system-riscv32 \
    -machine virt \
    -cpu rv32 \
    -smp 1 \
    -m 256M \
    -display none \
    -chardev stdio,id=rosxcon,signal=off \
    -serial chardev:rosxcon \
    -kernel "$dir/riscv32" \
    -initrd "$dir/rom.img" \
    -no-reboot \
    "$@"
