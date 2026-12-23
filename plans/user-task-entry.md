# User task entry and exit — user code never returns into the kernel

> **Status:** built (2026-12-23). Written against `main@1f6812f`; M0, M1, M2 and V executed on `claude/funny-babbage-0ufezs` in PR #245, after #243 and #244 merged. Evidence log: `plans/user-task-entry-impl.md`.
> **Origin:** MMU preparation step P2 (`plans/mmu-roadmap.md`). A task in user mode cannot return into a kernel function.
> **Evidence base:** `kernel/src/task.rs`, `kernel/src/syscall/{process,hosts}.rs`, `usrlib/src/{runtime,syscall}.rs`, `usrlib/linker.ld`, `system/src/exit.rs`, `docs/architecture/exit-status-and-ownership.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and `docs/architecture/exit-status-and-ownership.md` first.

## Goal

- (A) A program ends by the `Exit` syscall from `usrlib`, not by returning from `main` into the kernel.
- (B) A spawned thread ends the same way.

`Spawn` gains an argument register (a user ABI change that needs the maintainer's approval). Syscall numbers, `system/`, `protocol/*`, the public `Syscall::spawn` signature and the 486 floor do not change. No user mode is added.

## Today

- `usrlib/linker.ld` says `ENTRY(main)`: the kernel enters the compiler-generated `main(argc, argv)`, which calls the `start` lang item in `usrlib/src/runtime.rs`. `start` calls the app's `main` and returns 0.
- `elf_task_wrapper` (`kernel/src/task.rs`) allows preemption, calls the entry and passes its return value to `terminate_with_status`.
- `task_wrapper` allows preemption, calls a `fn()` and calls `terminate_and_yield`. Both kernel function tasks (`kstatsd`) and user `Spawn` threads use it.
- `decode` reads only the first argument of `Spawn`. `Cpu::initialize_stack` takes two parameters and `Task::prepare_entry` passes 0 as the second.

**Unverified:** the C signature of the compiler-generated `main` on the three user targets (settle at M0 by disassembling one app for each).
**Unverified:** that `ENTRY(_start)` pulls `_start` out of the `usrlib` rlib (settle at M1 by checking `e_entry` of the built apps).
**Unverified:** whether PR #242 (kernel pipes) merged first. It changes `runtime.rs`; if it did, `_start` must keep its end-of-program work before `Exit`.

## Design

- `usrlib/src/runtime.rs` gains `_start(argc, argv) -> !`: call `main`, then `Syscall::exit` with its return value. `usrlib/linker.ld` says `ENTRY(_start)`.
- `usrlib` gains `thread_start(function: usize) -> !`: call the `fn()`, then `Syscall::exit(0)`. `Syscall::spawn(entrypoint)` sends `(thread_start, entrypoint)`.
- `Spawn` becomes `(entry, argument)`. The kernel enters `entry(argument)`. `Task` stores the argument and `prepare_entry` passes it as the second parameter to a new `user_thread_wrapper`.
- The kernel keeps its two wrappers as entry shims, because the new task itself allows preemption. Their code after the call stays as a fallback until roadmap step R3 replaces the shims with an entry to user mode.
- `task_wrapper` stays for kernel function tasks.

Compatibility: an old app on a new kernel still works, because it ignores the argument and returns into the fallback. A new app on an old kernel does not work. Kernel, ROM and disk images are rebuilt together.

New `unsafe` is needed in `usrlib` (the `main` declaration, the exported `_start`, the call through a function address). Record it as the `record-unsafe-or-baseline-raise` skill says.

## Milestones

### M0 — pin the behaviour
Settle the **Unverified:** items in `plans/user-task-entry-impl.md`. Confirm that the `exit_status` integration suite pins the status of a returning `main`, and that the `threads` app pins a returning thread. Add a case where one is missing.
Gate: `cargo test -p kernel -- --test-threads=1`, `cargo xtask check` and `cargo xtask test` pass on unchanged production code.

### M1 — programs enter at `_start`
`usrlib/src/runtime.rs`, `usrlib/linker.ld`, the `unsafe` record, `docs/architecture/exit-status-and-ownership.md`.
Gate: `cargo xtask check`; every built app has `_start` as its entry; the integration suites of `x86_64`, `x86_32` and `riscv64` pass.

### M2 — threads enter at `thread_start`
The `Spawn` argument in `kernel/src/syscall/{process,hosts}.rs` and `kernel/src/task.rs`, the trampoline and `spawn` in `usrlib`, the unit tests for the argument, the docs. One commit for both sides of the ABI.
Gate: the gate of M1.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill on the final head, plus the `riscv64` integration suite as in `.github/workflows/ci.yml`.

## Out of scope

User mode, a kernel stack for each task, and removal of the kernel entry shims (roadmap step R3).
