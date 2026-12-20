---
priority: normal
date: 2026-12-13
trigger: the first platform that needs a non-chain boot medium, or the second non-x86 family registers
---

# The boot-disk builder is x86-specific behind a registry re-export

PR #232's M1 gave `runner-registry` a `pub use x86_runner::chain`, so
`xtask/src/boot_disk.rs`, `xtask/src/boot_image.rs` and
`tests-integration/src/fat_disk.rs` build the x86 chain-boot disk through
the registry instead of naming `x86_runner` directly. That is an import-path
change, not the move: the builder kit — partition and stage2 layout
constants, `Stage2Flavor::for_arch`, the chain assembly — is still x86 code
in an x86 crate, and the family-agnostic registry now hides the name rather
than removing the coupling. The plan (M1 of `plans/riscv64-virt-port.md`)
said the builder moves behind the runner so `xtask` and the harness stop
naming a family; riscv64 is the first non-x86 caller and it needs no disk
at all, which is the moment the question stops being theoretical.

Work: move the x86 builder behind a `PlatformRunner` method or into an
x86-only crate the registry hides, so no family-agnostic file assembles a
chain disk. The launch coupling recorded by the deleted
`boot-disk-builder-is-x86-specific.md` is already resolved
(`resolve_boot_medium`, `interactive_data_disks`); what remains is the
builder.

Default until then: the builder stays in `x86-runner` behind the registry
re-export, and the re-export is named as x86 knowledge wherever it is read.
