# Harden x86_64-mmu (R2) — null page, read-only kernel, stack guards, faults

> **Status:** built (2027-01-01), PR #270. M0–M4 and final V are recorded in `plans/x86-64-mmu-hardening-impl.md`.
> **Origin:** roadmap step R2 (`plans/mmu-roadmap.md`). The maintainer approved on 2026-12-31: a new exit reason in `system/`, the TSS fault stacks in this step, and the fault policy below.
> **Evidence base:** `arch/x86/x86_64-mmu/`, `arch/x86/x86_64-generic/`, `arch/x86/x86-bootloader/{common/src/pagetable.rs,stage2/src/longmode.rs}`, `kernel/src/{kernel,task_stack}.rs`, `kernel/src/lifecycle/mod.rs`, `kernel/src/memory/memory_manager.rs`, `kernel/src/syscall/user_memory.rs`, `memory/flat`, `system/src/exit.rs`, the diff of PR #266.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md`, `docs/architecture/memory-models.md`, `docs/architecture/memory.md`, `docs/architecture/scheduling-and-interrupts.md` and `docs/architecture/exit-status-and-ownership.md` first.

## Goal

On `x86_64-mmu`:

- (A) A CPU fault is reported. A fault in app code ends that program. A fault in kernel code halts the machine.
- (B) The null page is unmapped, and kernel code and read-only data cannot be written.
- (C) Each task stack and the boot stack have an unmapped guard page below them.

`system/` gains one exit reason. No new syscall, nothing in `protocol/*`, no new third-party dependency, no change to the 486 floor. The other ports keep their behaviour. There is still no protection between programs: apps run in ring 0 until R3.

## Today

- The twin installs no CPU exception handler (`src/interrupts.rs`, `build_idt`). A fault resets the machine.
- It has no TSS. Tasks and the kernel code that serves them run in ring 0 on one stack, so a fault on a bad stack cannot push its frame.
- It maps 0 to 4 GiB with writable 2 MiB pages. The low and the high window share one PDPT (`fill_identity_map`), so one entry change covers both.
- `CR0.WP` is off: stage2 sets only `CR0.PG`. Ring 0 ignores read-only entries.
- The GDT is in `.rodata` (`src/boot.S`). Its descriptors have the accessed bit clear, so the CPU writes to it.
- `linker.ld` does not align sections to 4 KiB.
- `TaskStack` asks `MemoryModel::allocate_stack` for 64 KiB and returns it with `release`, which does not say that the block is a stack.
- The free list accepts alignments above its own (`plan_carve`).
- `validate_range` rejects address 0 and overflow. Other bad user pointers reach the kernel copy.
- `TaskLifecycle::kill` refuses a `Running` task. PR #266, not merged, makes it end a whole program and adds `group_members`.

**Unverified:** that `sweep` never frees a `Stack` block and that `group_bytes` users accept the larger stack blocks (read the tier code and its tests at M0); that `cargo xtask check` runs host tests of `x86_64-generic` (`cargo test -p x86_64-generic`, M0); that no code reads page 0 or writes kernel text or read-only data (the suite at M2); that the fault path keeps `[IRQGUARD]` silent (M4).

## Design

### Faults

The twin's TSS has two interrupt stacks: one for the other faults, one for the double fault, so that a fault inside a fault report is still caught. The handlers cover vectors 0, 6, 8, 12, 13 and 14. The GDT moves to `.data` and gains the TSS descriptor. The selectors that `STAR` uses do not move.

A report is one line: `[FAULT] vector=14 error=0x2 addr=0x0 rip=0x... task=shell`. A fault is the app's when the saved `RIP` is below `0xFFFF_8000_0000_0000` and either the saved `IF` is 1 or the current task is an ELF/spawned-thread user task with saved `IF` 0. The task-kind check covers first dispatch without classifying kernel function tasks as apps. Everything else is a kernel fault. An app fault prints `[FAULT] app fault, ending program` and ends its group; a kernel fault prints `[FAULT] kernel fault, halting` and halts.

### Ending the program

`system::exit` gains `EXIT_REASON_FAULTED = 3`. `usrlib::exit::ExitStatus` gains `Faulted`, and the shell prints `name faulted`.

`Kernel` gains one public entry that a port calls from its fault handler. It ends the other live members of the current task's group with the faulted status through the teardown that `Kill` uses, then ends the current task through `terminate_with_status`. The current task goes last, so the group is released once. This needs `group_members` from PR #266.

### Tables

The loader's `fill_identity_map` stays the base. The port then replaces every 2 MiB entry from 0 to the end of the highest usable block or initrd with a table of 4 KiB entries. It cuts these tables from the top of the largest usable block before `bootstrap`: 4 KiB for each 2 MiB of RAM, 256 KiB at 128 MiB and 8 MiB at most. Addresses above RAM keep 2 MiB pages, which covers the APIC.

Then: page 0 is not present; `.text` and `.rodata` are read-only; `linker.ld` aligns sections to 4 KiB; CR3 is loaded and `CR0.WP` is set.

The table edits are pure functions over table memory in `x86_64-generic`, with host tests.

### Guard pages

A new crate `memory/guarded` holds `GuardedMemory`, generic over a trait that unmaps a page, maps it and says whether it is mapped. The twin implements the trait and selects the model in `Platform::Memory`. `kernel/` does not change.

`allocate_stack` asks the store for one page more, aligned to 4 KiB, unmaps the first page and returns the address after it. `release` asks whether the page below the block is unmapped. If it is, it maps the page again and frees the larger block. Guards are the only unmapped pages inside usable RAM. Image and heap blocks behave as in `FlatMemory`. `invlpg` follows each change.

The boot stack gets a guard page in `boot.S`.

### What R2 does not catch

- A stack that overflows while kernel code runs on it, in a syscall or an interrupt, halts the machine. R3 gives each task a kernel stack.
- An interrupt that arrives with less than one interrupt frame of stack left can be lost.
- An app can halt the machine by giving a syscall an output pointer into kernel text (`docs/todo/kernel-copy-fault-halts-the-machine.md`). R4 checks the pointer.

### The probe

`apps/faultprb`, with a help spec: `null` writes to address 0, `high` writes to 4 GiB, `text` writes to the start of kernel text, `overflow` recurses, `thread` faults in a second thread, `syscall` passes kernel text as an output pointer. It is in the two x86 rosters only. The suite `fault_probe` runs on `x86_64-mmu` and skips elsewhere. Each case that halts is its own boot.

## Milestones

### M0 — pin the behaviour
The probe with `null` and `text`, and a test that both return and exit cleanly on the twin. Record the twin's kernel size and free memory. Settle the first two **Unverified:** claims in `plans/x86-64-mmu-hardening-impl.md`.
Gate: `cargo xtask check`; `ROSX_ARCH=x86_64-mmu cargo xtask test`.

### M1 — report faults
TSS, GDT in `.data`, handlers. Every fault is reported and halts. Test `high`.
Gate: `cargo xtask check`; `ROSX_ARCH=x86_64-mmu cargo xtask test`.

### M2 — 4 KiB tables
The tables, the null page, read-only sections and `CR0.WP`. `null` and `text` now report and halt.
Gate: the gate of M1, then `cargo xtask test`.

### M3 — guard pages
`memory/guarded`, its arch rule, the boot stack guard. `overflow` reports and halts.
Gate: the gate of M2.

### M4 — end the faulting program
Needs PR #266 on `main`. The exit reason, the kernel entry, the shell line. `null`, `high`, `text`, `overflow` and `thread` end the program and the shell still answers. `syscall` halts. Update `memory-models.md`, `exit-status-and-ownership.md`, `scheduling-and-interrupts.md` and the roadmap.
Gate: the gate of M2; `fault_probe` passes three times in a row on the twin.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill on the final head.

New `unsafe` tokens and new baselines get records through the `record-unsafe-or-baseline-raise` skill. Free-memory pins in `rom_release.rs` move with the tables and the probe; re-pin to the measured value in the same commit.

## Out of scope

User mode and kernel stacks (R3), permissions between programs (R4), checking user pointers against page tables (R4), and faults on the other ports.
