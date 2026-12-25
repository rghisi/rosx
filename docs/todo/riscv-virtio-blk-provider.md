---
priority: low
date: 2026-12-19
trigger: the riscv64 port needs a disk root, persistence or a disk-backed test
---

# A virtio block provider for riscv64

`plans/riscv64-virt-port.md` boots from a ramfs, so the port has no block driver. A virtio-mmio block daemon would register with `blockd` as another provider (`attach`), using `MmioAcquire` for the device window and `IrqSubscribe` for its interrupt. Default until then: no block device on riscv64.

The riscv32 port (`plans/riscv32-virt-port.md`) has the same gap and shares this item: whichever port gets it first leaves the other tracked here.
