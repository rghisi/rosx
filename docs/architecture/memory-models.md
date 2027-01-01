# Memory models

> **Status:** R0 is built (2026-12-23): `kernel/` defines `MemoryModel`, `memory/flat` is the first model, and every port selects it at compile time (`check-modes` keeps `kernel/` free of `cfg(feature`). R1 is built (2026-12-26): the `x86_64-mmu` twin runs the flat model on page tables its kernel owns (`plans/x86-64-mmu-port.md`). Everything else here is still a design target. `docs/architecture/memory.md` describes the code as it is. The order of work is `plans/mmu-roadmap.md`.

## Invariants (binding from roadmap step R0)

- A port selects its memory model at compile time, as an associated type of `Platform`. There is no runtime switch.
- `kernel/` defines the trait and names no implementation. It holds no `cfg(feature)` — `check-modes` fails on any `cfg`, `cfg!` or `cfg_attr` predicate naming the `feature` key under `kernel/src` — and no "has an MMU" test.
- An implementation lives in its own crate under `memory/`. A port depends on exactly one, so a flat kernel compiles no paging code.
- `kernel/` states what it wants (memory for an image, a stack or a heap; release; destroy). It does not state how (pages, tables, permissions).
- The model chooses where memory goes. `kernel/` assumes no page size.
- `kernel/` and user space must not assume that a user address is a physical address.
- Groups share data only by copy or by an explicit grant.
- User space assumes neither translation nor protection. The same app binaries run on both models of one architecture.

## Shape

```
kernel/              defines MemoryModel, knows no mode        (built)
memory/flat/         allocate now; faults never happen         (built)
memory/paged/        regions, frames, demand paging; generic over page tables (design)
arch/x86/x86_64/       Memory = flat                           (built)
arch/x86/x86_64-mmu/   Memory = flat over kernel-owned identity tables (built, R1)
```

`Kernel` holds the model as `&'static dyn MemoryModel`, as it holds `ElfArch`. The choice is made at compile time and no generic parameter spreads through the kernel.

## How the trait grows

Each step adds only what it uses. An operation with no caller is not added.

| Step | Operations added |
|---|---|
| R0 (built) | allocate image, stack and heap; release one block; destroy a group; count a group's bytes |
| R3 | activate a group's space on a context switch; prepare the first entry to user mode |
| R4 | permit or refuse a user access; grant a range to a group (`RomMap`, `IoAcquire`) |
| R5 | copy in and copy out through a translation |
| R6 | resolve a fault: done, waiting for a page, or kill |

A flat model implements the later operations trivially. `kernel/` still handles every answer, so it needs no test for the mode: a flat port without port-level fault handlers never reports a fault. The x86_64-mmu twin uses the flat model but its port installs fault handlers that report and halt faults; ending a faulting program remains a later milestone. M2 refuses boot maps with dropped regions, reserves kernel-owned tables before bootstrap, maps RAM with 4 KiB leaves, leaves page 0 absent and addresses above RAM on 2 MiB pages, marks `.text` and `.rodata` read-only, and sets `CR0.WP`.

## Requirements that R6 places on earlier steps

- The disk and filesystem drivers are user-space daemons. A page fault that needs a disk becomes a request to a pager task while the faulting task waits.
- The pager, `vfsd` and `blockd` must never fault on the paging path. Their memory is pinned.
- A user copy can block. The kernel copies before it borrows a manager, never while it holds one.
- The borrowed ELF image (`docs/decisions/elf-image-is-borrowed-at-load.md`, PR #244) must be pinned or copied.
- Lazy ELF loading breaks the invariant that the kernel keeps no ELF bytes after a load. The MMU ports must change it explicitly.

## Out of scope

Memory protection units (`docs/decisions/no-mpu-support.md`).
