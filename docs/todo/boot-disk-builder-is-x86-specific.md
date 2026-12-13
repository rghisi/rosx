---
priority: normal
date: 2026-12-13
trigger: the RISC-V port decides its boot medium
---

# The boot-disk builder is x86-specific

After `plans/runner-core-and-registry.md`, `xtask` and `tests-integration` still depend on `x86-runner` for one thing: assembling the x86 chain-boot disk. `xtask/src/boot_image.rs` and `boot_disk.rs` and `tests-integration/src/fat_disk.rs` use `x86_runner::chain` (partition and stage2 layout constants) and `Stage2Flavor::for_arch`. A RISC-V port has no stage1/stage2, so it either brings its own builder or boots a kernel directly.

Work: once the RISC-V boot medium is chosen, move the x86 builder behind the runner (a `prepare_boot_disk` method or an x86-only crate the registry hides), so `xtask` and the harness name no family crate. Until then the call sites are fixed and listed by the M3 gate of the plan.

Default until then: the builder stays in `xtask` and the harness, named as x86 code.
