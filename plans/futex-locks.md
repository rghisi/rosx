# Thread support: futex, locks and killing a whole program

> **Status:** planned (2026-12-31). Written against `main@d37bf19`. Nothing in this plan is built yet.
> **Origin:** the threaded TCP server design. It needs threads that can block on each other and can be stopped, and it gets its own plan after this one. Blocking sync was first sketched as phase B4 of `plans/threading-task-groups-option-b.md` (status proposed; parts of its file names and numbers are out of date).
> **Evidence base:** `kernel/src/{lifecycle,future,syscall}/`, `kernel/src/task_manager.rs`, `system/src/syscall_numbers.rs`, `usrlib/src/{syscall.rs,allocator/mod.rs}`, `apps/shell/src/launcher.rs`, `apps/threads/src/main.rs`, `system/src/boot_disk.rs`, `tests-integration/{src/arch.rs,tests/ipc_bugs.rs}`, `docs/architecture/{exit-status-and-ownership,syscall-edge,ipc-and-futures,psx}.md`.
> **Audience:** an agent that executes this plan with no other context. Read `AGENTS.md`, `docs/architecture/design-review-checklist.md` and the three architecture docs named above first.

## Goal

- A. A thread can block until another thread wakes it.
- B. `usrlib` has a mutex and a condition variable built on that.
- C. `Kill`, and so Ctrl-C, ends every thread of the program it targets.
- D. An integration suite proves A to C with classic synchronisation problems.

The maintainer approved on 2026-12-31: two new syscalls, `Kill` ending the whole program, the mutex, the condition variable and `syncprobe` with its suite. No new third-party dependency, no `protocol/*` change, same 486 floor. Anything else that changes `system/` needs a new approval, except the error codes and the app table rows named here.

## Today

- The only user-side waits for another thread are `WaitFuture` on its completion and spinning. The `usrlib` allocator lock spins with `task_yield` (`allocator/mod.rs`).
- `Spawn` puts a thread in the caller's group. The group owns the image and the memory, and both live until the last member ends.
- `TaskLifecycle::kill` tears down one task, the owner of the completion future. It refuses the caller and a `Running` target. **Read in the code, unverified by test:** Ctrl-C on a program with threads leaves the other threads alive.
- Only the shell calls `Syscall::kill` (`launcher.rs`, two sites).
- IPC connections belong to one task. This plan does not change that.
- One CPU, and kernel code runs with IF=0, so a syscall that reads a user word and then registers a waiter cannot be interleaved with a wake.
- Syscall numbers 38, 39, 46 and 47 are retired. 52 is the first free number.
- MIPS user code gets `ll`/`sc` emulated (`docs/architecture/psx.md`).

## Design

### Futex

| Syscall | Number | Arguments | Result |
|---|---|---|---|
| `FutexWait` | 52 | address, expected `u32` | a future handle, or an error when the word differs |
| `FutexWake` | 53 | address, count | the number of waiters woken |

- The kernel reads the word through `UserMemory`, with its null and alignment checks. A new error code says the value differed.
- `FutexWait` answers a future like a timer or a receive: `WaitFuture` blocks on it, a waitset can hold it and `FutureCancel` releases it.
- The waiter table is a pure structure in its own module, keyed by (group, address), woken first in, first out. Threads of one program share a key; two programs never do.
- A waiter leaves the table when it is woken, cancelled, or its task or group ends. A dead waiter never takes a wake from a live one.
- A full future registry answers the existing capacity error.

### `usrlib::sync`

- `Mutex<T>` with a guard: three states (free, held, contended), no syscall without contention.
- `Condvar`: a sequence word; `wait(guard)`, `notify_one`, `notify_all`. Callers loop on their condition.
- Both reach the kernel through a small trait, so host tests drive them with a fake futex.
- The allocator lock becomes this mutex. Its wait must not allocate; if `FutexWait` cannot register, it yields and retries.
- No timeout, no poisoning and no semaphore.

### `Kill`

The target is every live task of the owner's group. Each is torn down by the existing path, stamped `Interrupted(0)` and retired; the last one releases the group. The refusals stay: an ended target, the caller, a `Running` target. When the target is in the caller's own group, only that task dies, as today (`docs/decisions/kill-inside-one-program-ends-one-task.md`).

### `syncprobe`

A test app in the `tests` directory, in the x86 roster and `RISCV64_APPS`, not in `PSX_APPS` (that roster is trimmed for capacity). `syncprobe help` lists:

| Case | Passes when |
|---|---|
| `philosophers` | five threads, one mutex per fork taken in index order, each eats the set number of meals and no fork has two holders |
| `smokers` | an agent puts two of three ingredients on a table from a fixed sequence; each smoker waits on a condition variable and smokes exactly as often as its pair was served |
| `buffer` | producers and consumers over a small bounded queue; every item arrives exactly once |
| `hang` | threads block forever; used by the `Kill` test |

Each case yields inside its critical sections so that other threads run there, prints one `SYNCPROBE <case> PASS` or `FAIL` line and exits non-zero on failure.

Registration: `Cargo.toml`, `USER_APPS`, `APP_DIRECTORIES`, `RISCV64_APPS`, their pinned tests, `xtask/arch-rules.txt` and `.claude/skills/design-review/references/subsystem-map.tsv`.

## Milestones

### M0 — pin the behaviour
Kernel unit tests: `kill` ends only the named task and a sibling in its group stays live; a killed thread does not release the group. Record the allocator benchmark baseline with `new-plan-step`'s recording rule.
Gate: `cargo xtask check`; `ctrl_c` and `bench_allocator` pass on x86_64 and x86_32.

### M1 — `Kill` ends the program
The design above, with unit tests for: a sibling blocked on the main task's completion, a sibling blocked on IPC, a background pipeline stage, and the same-group case. Update `exit-status-and-ownership.md`.
Gate: `cargo xtask check`; `ctrl_c`, `pipes` and `shell_background` pass on x86_64 and x86_32.

### M2 — the futex
The table, the two syscalls, their `syscall-edge` domain code and `usrlib` wrappers. Unit tests: differing value, wake with no waiter, wake count and order, cancel, a waiter killed before the wake, group release, registry full. New `docs/architecture/futex-and-locks.md`, linked from `AGENTS.md` in the same commit. The wrappers have no caller yet: push M2 with M3.
Gate: `cargo test -p kernel -- --test-threads=1`; `cargo xtask check`.

### M3 — mutex, condition variable and the allocator
`usrlib::sync` with host tests, and the allocator on the mutex. New `unsafe` follows `record-unsafe-or-baseline-raise`. Run the allocator benchmark again and record the difference.
Gate: `cargo test -p usrlib`; `cargo xtask check`; `bench_allocator`, `stress_mixed_preemption` and the boot test pass on x86_64 and x86_32.

### M4 — `syncprobe` and its suite
The app, its registration and `tests-integration/tests/sync_probe.rs`, guarded by `requires_roster_app`: one case per problem, plus `hang` followed by Ctrl-C, after which `ps` shows no `syncprobe` threads. To check that the suite can fail, break the mutex once locally, run it and record the output; do not commit the break.
Gate: `cargo xtask check`; `sync_probe` passes three times in a row on x86_64, x86_64-mmu and x86_32, and is run on riscv64, riscv32 and psx (psx skips by roster) with the outcome recorded.

### V — merge evidence
`cargo xtask verify` through the `xtask-verify` skill, on the final head.

## Out of scope

- Connection handoff and the threaded HTTP server: the next plan.
- Sharing one IPC connection between threads.
- Threads left running after the main thread ends or panics: `docs/todo/threads-outlive-the-main-thread.md`.
- A lock held by a thread that died: `docs/todo/usrlib-mutex-held-by-a-dead-thread.md`.
- Semaphores, lock timeouts and SMP.
