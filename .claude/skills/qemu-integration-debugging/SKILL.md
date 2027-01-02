---
name: qemu-integration-debugging
description: Avoid the recurring traps of the QEMU integration harness. Use before you run the integration suites by hand, before you boot QEMU by hand, and when a boot looks silent or an x86_32 run fails at once.
---

# qemu-integration-debugging

Each rule below comes from a friction-log entry in `plans/`. The harness facts are in `docs/architecture/boot-media-and-harness.md`. Run suites through the `xtask-verify` skill.

## Set up a by-hand run

1. Run `bash .claude/skills/qemu-integration-debugging/scripts/by-hand-env.sh <x86_64|x86_64-mmu|x86_32>`. It prints `ROSX_ARCH` and the absolute `ROSX_KERNEL_ELF`. It names each missing kernel or boot-chain file and the command that builds it.
2. `ROSX_KERNEL_ELF` must be an absolute path. The harness canonicalizes it against the test process directory, so a relative path fails at once.
3. The kernel directory is not the package name. The x86_32 kernel is `target/rosx-i486/release/rosx-x86_32`. Take the path from the script. Do not write it by hand.
4. Run the suite with `ROSX_ARCH=<arch> ROSX_KERNEL_ELF=<path> cargo test -p tests-integration -- --test-threads=1`. For artifacts built by the container wrapper, pass the absolute container target root as the third argument: `by-hand-env.sh <arch> release "$PWD/target-container"`. `rerun-failed.sh <name> --arch <arch> --container` uses that same target root automatically.
5. The accelerator knob is `ROSX_QEMU_ACCEL=kvm|tcg`. Unset, QEMU picks kvm silently when `/dev/kvm` is usable. `kvm` aborts the run at once when `/dev/kvm` is not usable. Which accelerator ran is stated in the bench record header (`accel`). The icount knob is `ROSX_QEMU_ICOUNT=1`: it appends `-icount shift=0,sleep=off` and panics unless `ROSX_QEMU_ACCEL=tcg` is set explicitly; `icount` is in the record header's comparable set.

## Which arch a command covers

- `cargo xtask test` covers one arch. It reads `ROSX_ARCH` and defaults to x86_64. Run `ROSX_ARCH=x86_32 cargo xtask test` for the 32-bit port.
- `cargo xtask check` runs the unit tests for x86_64 only. It runs no QEMU suite.
- `cargo xtask verify` covers x86_64 and x86_64-mmu by default and builds those kernels itself. It refuses to start when `ROSX_KERNEL_ELF` is set. Use `verify all` for every port and the boot test; CI is the final gate.

## Do not break your own run

- Do not start a build in the background while you still edit the tree. It compiles the half-edited tree and fails.
- Do not start a host x86_32 suite while a host x86_64 suite runs. Host runs share `target/`; container runs use separate `target-container` trees and the wrapper's limit and networks. A log tail of a running suite is not a verdict.
- Do not delete `target/suite-logs/` or other raw logs before you write their numbers in the impl file.

## Read a boot correctly

- A by-hand QEMU boot needs `-monitor none -serial none -parallel none`. The default monitor swallows the debug stream, and a healthy boot then looks silent. A deliberate-failure proof needs the same flags.
- A serial or debug capture can drop a line. Do not conclude that a line is absent from one capture. Take at least two captures.
- A stage banner burst can scroll off between two slow steps. Use a step of 100 ms when you need the banners.
- A silent boot with empty captures on `partitioned_hdd_flow` (x86_32) is a catalogued flake. Run that suite once more against the same kernel. See `plans/integration-flakiness-assessment-2026-11-20.md`.

## CI forensics

- `gh run list --event push` lists pushes to every branch. Add `--branch main` before you state how often `main` fails.
- A cached `target/` can hold an old boot disk image that satisfies a "file exists" check. A boot disk must prove itself, for example by the slice at LBA 2048.
