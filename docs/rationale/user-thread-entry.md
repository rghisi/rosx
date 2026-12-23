# User thread entry through `thread_start`

## Why this is hard

A spawned thread is user code the kernel must enter and that must not
return into a kernel function. `Spawn` carries two addresses — the
trampoline and the spawned function — so the kernel enters the user
trampoline with the function as its argument, and the trampoline leaves
through the `Exit` syscall. The trampoline lives in the always-compiled
part of usrlib, not behind the `runtime` feature, because `Syscall::spawn`
names it in every build.

## Invariants relied on

- The kernel's `user_thread_wrapper` receives `(entry, argument)` from
  `Task::prepare_entry` through `Cpu::initialize_stack`'s two parameter
  slots and calls `entry(argument)`; the trampoline is `extern "C" fn(usize)`.
- The trampoline exits with the raw `Exit` syscall and deliberately does
  not call `Syscall::exit`: the stdio statics belong to the whole process
  and the first thread out must not close the process pipes for the rest
  (the M0-pinned `threads` output depends on this).
- The wrapper's `terminate_and_yield` after the call is the fallback for
  an entry that returns — an old app whose thread function is `fn()` and
  ignores its argument — until roadmap step R3 replaces the shims.
- An old app on a new kernel spawns with `(function, 0)`: the wrapper
  calls `function(0)` and the extra argument is ignored on all three ABIs.

## What breaks if changed

- Making the trampoline call `Syscall::exit` detaches the process's stdio
  on the first thread exit and truncates or misroutes every later print.
- Swapping the two `Spawn` registers enters the spawned function with the
  trampoline address as its argument and jumps into garbage.
- Removing the wrapper's post-call `terminate_and_yield` turns a returning
  thread into a fall-through into the scheduler's next state.

## Evidence

`plans/user-task-entry.md` M2; the kernel unit tests pin the decode of
both registers and the task's stored argument; the `threads` app and the
`boot_and_exit_status` suite pin the returning-thread status on all three
arches.

## Status

verified
