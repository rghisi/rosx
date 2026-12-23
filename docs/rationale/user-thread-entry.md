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
  (the piped `threads` case in `boot_and_exit_status` pins this: under a
  `Syscall::exit` mutation its wc count falls below the case's
  `PIPED_THREADS_MIN_PIPE_LINES` floor).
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
both registers and the task's stored argument. The returning-thread
status: the `threads` app's S5 scenario reaps a worker that returns with
`wait_for_exit_status` and prints `S5 WORKER_EXIT=Clean(0)`, which the
`boot_and_exit_status` case `returning_threads_terminate_and_wake_their_parent`
expects on every arch the suite runs. The no-detach choice:
`piped_threads_do_not_close_the_pipe_for_the_rest_of_the_program` fails
under a `Syscall::exit` mutation — its wc count falls below the case's
`PIPED_THREADS_MIN_PIPE_LINES` floor; the impl log records the measured
counts.

## Status

verified
