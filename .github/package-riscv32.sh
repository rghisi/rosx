#!/bin/bash
# Stage the riscv32 release payload into one flat directory: the kernel ELF
# as riscv32, the ROM image as rom.img, and the run.sh template as run.sh.
# The release job tarballs that directory as rosx-riscv32.tar.gz, so the
# staging happens where the files are built (plans/release-assets-all-ports.md).
#
# Usage: package-riscv32.sh <kernel-elf> <rom-img> <stage-dir>
set -eu

if [ $# -ne 3 ]; then
    echo "usage: $0 <kernel-elf> <rom-img> <stage-dir>" >&2
    exit 2
fi

kernel="$1"
rom="$2"
stage="$3"
here="$(cd "$(dirname "$0")" && pwd)"

if [ ! -f "$kernel" ]; then
    echo "package-riscv32: no kernel ELF at $kernel (run cargo xtask build riscv32 first)" >&2
    exit 1
fi
if [ ! -f "$rom" ]; then
    echo "package-riscv32: no ROM image at $rom (run cargo xtask build riscv32 first)" >&2
    exit 1
fi
if [ ! -f "$here/riscv32-run.sh" ]; then
    echo "package-riscv32: no run.sh template at $here/riscv32-run.sh" >&2
    exit 1
fi

rm -rf "$stage"
mkdir -p "$stage"
cp "$kernel" "$stage/riscv32"
cp "$rom" "$stage/rom.img"
cp "$here/riscv32-run.sh" "$stage/run.sh"
chmod +x "$stage/run.sh"
