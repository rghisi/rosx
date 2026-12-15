---
priority: normal
date: 2026-12-13
trigger: the RISC-V port decides its boot medium
---

# The boot-disk builder and the launch resolution are x86-specific

After `plans/runner-core-and-registry.md`, `xtask` and `tests-integration` still depend on `x86-runner` in two ways:

- **The builder residue.** `xtask/src/boot_image.rs` and `boot_disk.rs` and `tests-integration/src/fat_disk.rs` use `x86_runner::chain` (partition and stage2 layout constants) and `Stage2Flavor::for_arch` to assemble the x86 chain-boot disk. A RISC-V port has no stage1/stage2, so it either brings its own builder or boots a kernel directly.
- **The launch coupling.** `prepare_medium` and `interactive_data_disks` in `xtask/src/boot_disk.rs` are launch code, not builder code: they call `x86_runner::run_medium` and `x86_runner::persistent_hdd_data_disks` to resolve the boot disk and the persistent data disk for `cargo xtask run`. The `PlatformRunner` trait has no method that resolves the boot medium, so a second platform must edit this file to launch.

Work: once the RISC-V boot medium is chosen, move the x86 builder behind the runner (a `prepare_boot_disk` method or an x86-only crate the registry hides) and give the trait a boot-medium resolution (the medium `cargo xtask run` launches and its data disks), so `xtask` and the harness name no family crate. Until then the call sites are fixed and listed by the M3 gate of the plan.

Default until then: the builder and the launch resolution stay in `xtask` and the harness, named as x86 code.
