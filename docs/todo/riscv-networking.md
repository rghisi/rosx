---
priority: low
date: 2026-12-19
trigger: the riscv64 port needs the IP stack or a network test
---

# Networking on riscv64

`virt` offers virtio-net and PCIe NICs. `ne2kd` and `pcid` are x86 port-I/O drivers and are left out of the riscv ROM. A virtio-net or PCI driver implementing `net-protocol` would let `ipd` run unchanged. Default until then: no NIC on riscv64.
