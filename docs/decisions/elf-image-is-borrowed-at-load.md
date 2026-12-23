---
status: decided
date: 2026-12-21
revisit-when: user space gets its own page tables, or a second CPU can write a caller's memory during its syscall
---

# LoadElf borrows the caller's ELF image

## Question

Does `LoadElf` copy the image into kernel memory, or borrow the caller's bytes?

## Chosen

Borrow them through `UserMemory::read_image`, after a null check, the overflow check and the `isize::MAX` length cap. The loader copies segments into program memory once. The caller is parked in the syscall, so the bytes are stable.

## Alternatives

- Copy the whole image first: an extra allocation the size of the image, which matters on the 486 baseline.
- Load segment by segment through `copy_in`: changes the loader's input from a slice to a reader; more work than the current trust model needs.

## Consequences

One raw borrow of user memory remains after `plans/user-memory-copy.md`.
