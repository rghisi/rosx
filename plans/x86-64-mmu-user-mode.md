# User mode on x86_64-mmu (R3) — apps in ring 3, a kernel stack for each task

> **Status:** planned (2027-01-02). Written against `main@494229d`. Nothing in this plan is built yet.
> **Origin:** roadmap step R3 (`plans/mmu-roadmap.md`), after R2 (`plans/x86-64-mmu-hardening.md`). The maintainer approved on 2027-01-02: syscall pointers are checked in this step, and the kernel heap stays open to apps until R4.
> **Evidence base:** `arch/x86/x86_64-mmu/src/`, `arch/x86/x86_64-mmu/linker.ld`, `arch/x86/x86_64-generic/src/pagetable.rs`, `memory/guarded`, `kernel/src/{task,task_stack,state,kernel}.rs`, `kernel/src/platform/{cpu,memory}.rs`, `kernel/src/syscall/user_memory.rs`, `usrlib/src/{runtime,syscall}.rs`, `usrlib/src/arch/x86_64.rs`, `docs/rationale/user-thread-entry.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/memory-models.md`, `docs/architecture/scheduling-and-interrupts.md` and `docs/architecture/syscall-edge.md` first.

## Goal

On `x86_64-mmu`:

- (A) Apps and their threads run in ring 3. Privileged instructions fault.
- (B) Each user task has a kernel stack that apps cannot access. The kernel image, the page tables and the kernel stacks are supervisor-only.
- (C) A syscall pointer to memory the app cannot access returns an error.

No change to `system/`, `protocol/*`, the third-party dependencies or the 486 floor. The same app binaries run on both x86_64 ports. The other ports keep their behaviour. The kernel heap and other programs' memory stay open to apps until R4.

## Today

- All code runs in ring 0. The identity and higher-half maps have no user bit.
- A user task starts in a kernel function (`elf_task_wrapper`, `user_thread_wrapper` in `kernel/src/task.rs`) that calls the app entry. Ring 3 cannot execute it.
- `usrlib` leaves through the `Exit` syscall (`_start`, `thread_start`). The call that follows in each wrapper is a fallback that `docs/rationale/user-thread-entry.md` keeps until R3.
- A task has one `TaskStack` of 64 KiB. `ExecutionState::switch_to_task` saves and loads its stack pointer.
- `syscall_handler_entry` runs on the caller's stack and returns with `popfq` and `jmp rcx` (`src/syscall.S`).
- The GDT already has user data at `0x18` and user code at `0x20`, and `STAR` names them. The TSS has no `RSP0`.
- The kernel issues no `syscall` of its own (`grep -rn raw_syscall kernel/src`).
- App code, `usrlib` and `protocol/*` hold no privileged instruction. Port I/O is a syscall. `bench` reads the time stamp counter, which ring 3 may do.
- The kernel reaches user memory only through `KernelUserMemory`, which rejects null and overflow alone.
- A fault is classified by the saved `RIP`, `IF` and `TaskKind` (`src/interrupts.rs`, `handle_fault`).

**Unverified:** that no other path than `KernelUserMemory` dereferences a user address (read every syscall domain at M0); that `Dealloc` with a kernel address is refused (test it at M0, and record a todo if not); which existing benchmark shows syscall cost on the twin (`bench` and `fsbench` are the candidates, M0).

## Design

### The seam in `kernel/`

`Cpu` gains `user_mode(&self) -> Option<&dyn UserMode>`, default `None`. `UserMode` gives the kernel stack size, builds the first frame of a user task from (kernel stack top, user stack top, entry, two arguments) and activates a kernel stack before a switch. `kernel/` handles both answers, as it handles the answers of `MemoryModel`, and holds no `cfg`.

With `None`, tasks start and run as today. With a `UserMode`, a user task owns two stacks. `Task::stack` is the kernel stack, so the saved stack pointer and the depth check stay as they are. `user_stack` is the second one. A user task starts at the app entry itself: `_start(argc, argv)` from the program record, or `thread_start(function)`. The frame puts a zero return address on the user stack, so an entry that returns faults. Kernel tasks keep one stack and ring 0.

The kernel stack is 32 KiB. M1 records its deepest use over the whole suite.

### The port

- `TSS.RSP0` and one static hold the current kernel stack top. There is one CPU, so no `swapgs`.
- `syscall_handler_entry` saves the user `RSP`, loads the kernel stack and returns with `iretq`. `SFMASK` also clears `DF` and `AC`.
- The first entry is an `iretq` with `CS` `0x23`, `SS` `0x1B` and `IF` set.
- The `int 0x80` gate stays closed to ring 3.

### Pages

The user bit is set on usable RAM and the initrd, on every table level. It is clear on the kernel image, the page tables, page 0, device windows and everything above RAM. No SMEP or SMAP: the kernel still reads and writes user pages directly.

`MemoryModel` gains `allocate_kernel_stack` and `release_kernel_stack`, which default to the user stack operations. `GuardedMemory` guards a kernel stack as it does a user stack and also clears the user bit of its pages. Release sets the bit again before it frees the block. Kernel stacks are whole pages, so they share no page with other data.

### Syscall pointers

`MemoryModel` gains `permits(address, len, write) -> bool`, default `true`. `GuardedMemory` walks the tables: each page must be present and user, and writable for a write. `KernelUserMemory` takes the model at construction and asks it in every method. A refusal is `UserPointerInvalid`, the error that a null pointer gets today.

This moves `permits` from roadmap step R4 into R3. R4 narrows it to the caller's group.

### Faults

A fault is the app's when the saved `CS` has privilege level 3. This replaces the `RIP`, `IF` and `TaskKind` test. A kernel stack overflow hits a guard in ring 0 and halts. A user stack overflow faults in ring 3 and ends the program, so the two R2 limits on app stacks go.

### The probe

`faultprb` gains `cli`, `hlt` and `data` (write to kernel data): each ends the program. `syscall` now returns an error and the app exits cleanly. No app can cause a kernel fault after this step, so the halt report loses its integration test.

## Milestones

`cargo xtask test` runs one port: `x86_64`, or the one `ROSX_ARCH` names. A milestone that touches `kernel/` runs it for `x86_64`, `x86_64-mmu` and `x86_32`.

### M0 — pin the behaviour
`faultprb cli` and a test that it runs today without a fault. Record memory per task, syscall cost and kernel size on the twin. Settle the **Unverified:** claims in `plans/x86-64-mmu-user-mode-impl.md`.
Gate: `cargo xtask check`; `ROSX_ARCH=x86_64-mmu cargo xtask test`.

### M1 — two stacks, still ring 0
`UserMode`, the second stack, direct entry to the app, the syscall stack switch, the `iretq` paths with ring 0 selectors. Remove the wrappers' fallback only where the port no longer uses them. Behaviour does not change.
Gate: `cargo xtask check`; `cargo xtask test`; `ROSX_ARCH=x86_64-mmu cargo xtask test`; `ROSX_ARCH=x86_32 cargo xtask test`.

### M2 — ring 3
User bits, supervisor kernel stacks, user selectors, the fault test by `CS`. `cli`, `hlt` and `data` end the program.
Gate: the gate of M1.

### M3 — checked pointers
`permits`. `syscall` returns an error. Delete `docs/todo/kernel-copy-fault-halts-the-machine.md`.
Gate: the gate of M1.

### M4 — documents and cost
Update `memory-models.md`, `memory.md`, `scheduling-and-interrupts.md`, `syscall-edge.md`, `user-thread-entry.md`, `user-program-entry.md` and the roadmap. Record the M0 measurements again.
Gate: `cargo xtask check`; `fault_probe` passes three times in a row on the twin.

### V — merge evidence
`cargo xtask verify all --boot-test` through the `xtask-verify` skill on the final head. The default `verify` covers only the two x86_64 ports, and `kernel/` changes here.

New `unsafe` tokens get records through the `record-unsafe-or-baseline-raise` skill. Move the free-memory pins in `rom_release.rs` in the commit that changes them.

## Out of scope

Protection between programs and of the kernel heap (R4), address spaces (R5), SMEP and SMAP, `sysret`, more than one CPU, and user mode on other ports.
