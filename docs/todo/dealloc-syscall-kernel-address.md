---
priority: high
date: 2027-01-02
trigger: roadmap step R3 checked-pointer work
---

# Dealloc can release a live kernel-owned block

M0 found that `memory::decode` accepts a non-null pointer without a permission check and
`KernelMemoryHost::dealloc_owned` passes it to `MemoryModel::release`. The Tier 0 allocator checks
the allocation ledger but not `BlockOwner`, so a live `BlockOwner::Kernel` allocation can be freed
through this syscall; the syscall still answers zero.

The M0 `dealloc_of_kernel_text_currently_answers_zero` test uses an outside-region kernel-text
address. It proves that the edge does not return `UserPointerInvalid` and that this particular free
is rejected without changing group bytes. It does not make the live-kernel-block case safe.

R3 must add a checked release route before `MemoryModel::release`, refuse an inaccessible pointer
with `UserPointerInvalid`, and include `Dealloc` in the pointer-permission work. `LoadElf` remains
the documented borrowed-image exception; its whole image span must be validated before the twin's
page permissions are enforced.
