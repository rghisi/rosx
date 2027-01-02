# MMU roadmap — from a flat address space to demand paging

> **Status:** roadmap (2026-12-22). Written against `main@1f6812f`. P1, P2, P3 and R0 are built (2026-12-25); R1 is built (2026-12-26); R2 is built (2027-01-01). Each step gets its own plan when the step before it has landed. Design: `docs/architecture/memory-models.md`.

## Goal

Reach demand paging, copy-on-write and swap on new MMU ports, starting with `x86_64-mmu`. The current ports stay flat and keep their behaviour. Both kinds of port run the same app binaries.

## Preparation

| Step | Delivers | Plan |
|---|---|---|
| P1 | Fallible user copies; no kernel free of user cells | PR #243, PR #244 |
| P2 | Task and thread exit happen in user space | `plans/user-task-entry.md` |
| P3 | Image, stack and heap memory are separate requests | `plans/memory-request-purpose.md` |

P2 and P3 do not depend on each other.

## Steps

| Step | Delivers | Proof |
|---|---|---|
| R0 | The `MemoryModel` trait and `memory/flat` (`plans/memory-model-seam.md`) | Every existing port behaves as before |
| R1 | An `x86_64-mmu` port that uses the flat model on page tables the kernel owns (`plans/x86-64-mmu-port.md`) | The integration suite of `x86_64` passes on it |
| R2 | Hardening: null page unmapped, kernel text read-only, stack guard pages, faults reported, TSS fault stacks, faulting programs ended (`plans/x86-64-mmu-hardening.md`) | A deliberate bad access is caught; the shell survives an app fault |
| R3 | User mode, a kernel stack for each task, user-side syscall entry, checked syscall pointers (`plans/x86-64-mmu-user-mode.md`) | Apps run unprivileged |
| R4 | Page-granular user memory and permissions for each group | A task cannot read or write another group |
| R5 | A virtual address space for each group | Two apps run at the same address |
| R6 | a: zero-fill and stack growth. b: copy-on-write and lazy load. c: swap through a user-space pager | A workload larger than RAM completes |

R3 is the largest architecture change. R6c is the hardest design problem.

## Items to settle in the step that needs them

| Item | Step |
|---|---|
| Where the x86_64 code that both ports need lives (`x86-generic` is for code that is not bit-width-specific) | R1 (`docs/decisions/x86-64-shared-code-home.md`) |
| A new exit reason for a fault kill. Approved (`docs/decisions/mmu-faults-end-the-program-or-halt.md`) | R2 |
| Page-aligned segments in `usrlib/linker.ld`. It makes every app larger, on the 486 too | R4 |
| A page-frame allocator in `memory/paged`. The free list stays the kernel heap | R4 at the latest |
| `usrlib` allocator changes, only after the page-rounding waste is measured | R4 |

## Other ports

`x86_32`, `riscv64` and `riscv32` get MMU ports after `x86_64-mmu` reaches R4. The 486 pages with 4 KiB pages only and flushes the whole TLB on a space change. `docs/architecture/486-baseline.md` says "no paging" for the flat port and stays true for it. `riscv64` has no disk, so it cannot reach R6c until `docs/todo/riscv-virtio-blk-provider.md` is done.

## Cost

Each MMU port adds a kernel build and an integration run to CI.
