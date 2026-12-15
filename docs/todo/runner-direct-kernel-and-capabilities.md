---
priority: normal
date: 2026-12-13
trigger: the RISC-V port plan is written, or any second PlatformRunner implementation is added
---

# Direct-kernel boot and device capabilities for platform runners

`plans/runner-core-and-registry.md` gives `PlatformRunner` one boot medium: the unified boot disk, a plain `PathBuf` in `SessionSpec`. A direct-kernel platform (QEMU `-kernel`, as a RISC-V `virt` machine would use) has no boot disk. The RISC-V port adds, with its first caller, either an optional `boot_disk` or a `BootMedium` variant for the kernel ELF, and an `UnsupportedRequest` path for disks and NICs the platform lacks.

Also deferred until a platform lacks an x86 device: a `Capability` enum and `supports()` on the runner, and one-line guards in the device-specific integration tests (`ata_*`, hdd and partition flows, `ne2k_*`, `arp_*`, `ip_*`) that skip with a stated reason. Today every platform has these devices, so no guard would ever fire and none has a caller.

Default until then: one medium, `UnsupportedRequest` naming the request.
