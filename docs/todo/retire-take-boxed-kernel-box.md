---
priority: high
date: 2026-12-21
trigger: before enabling MMU isolation (Ring 3 / U-mode) or per-process heaps
---

# Retire `take_boxed` / `kernel_box` from the syscall ABI

`UserMemory::take_boxed` (`kernel/src/syscall/user_memory.rs`) and `kernel_box` (`usrlib/src/syscall.rs`, callers at `LoadElf`, `Connect`, and `Bind`) pass a user-held pointer to a kernel-heap-allocated Rust value (including fat pointers such as `&str` / `&[u8]`) across the syscall boundary and free that cell inside the kernel via `ForGroupMemory::free_owned`.

That couples the syscall ABI to Rust's internal pointer/layout representation and assumes user space and the kernel share one heap allocator and flat address space. Before enabling MMU isolation (Ring 3 / U-mode) or per-process heaps, replace those three syscalls' `kernel_box` arguments with explicit `(ptr, len)` register pairs and let user space own and free its own buffers.
