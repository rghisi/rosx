# User program entry through `_start`

## Why this is hard

A task in user mode cannot return into a kernel function, so the program
must leave through the `Exit` syscall instead of returning from its entry.
The kernel enters the ELF `e_entry` with argc/argv in the first two
parameter registers, and rustc emits the `start` lang item body under the
symbol `main` with the app's `main` call injected — so `_start` must reach
that generated symbol by name and forward the arguments untouched on all
three user ABIs.

## Invariants relied on

- `Cpu::initialize_stack` passes the first `Task::prepare_entry` parameter
  as the first argument and the second as the second, on x86_64
  (`rdi`/`rsi`), x86_32 (`[esp+4]`/`[esp+8]`) and riscv64 (`a0`/`a1`).
- The `start` lang item in this crate stays the body behind the `main`
  symbol: it stores argc/argv, initialises stdio from the startup marker,
  calls the app `main` and detaches stdio. `_start` adds nothing before or
  after that except the `Exit` syscall with the generated return value.
- `stdio::detach` swaps its pipe id to `NO_PIPE` and is idempotent, so the
  detach inside `Syscall::exit` after the generated `main` detached is a
  no-op, never a second close.
- An `extern` declaration names a symbol the final binary provides: every
  user binary is a bin crate, so rustc always emits `main`.

## What breaks if changed

- Renaming or removing the extern `main` declaration detaches the entry:
  `ENTRY(_start)` then enters a `_start` whose call target no longer
  exists at link time.
- Changing `_start` to consume or transform the parameters breaks the
  argument convention above: argc/argv reach `runtime::args()` unmodified,
  and every app's argv parsing depends on it.
- Removing the `Exit` syscall call turns the program back into a returning
  entry, which is the failure this plan exists to remove.

## Evidence

`plans/user-task-entry.md` M0 settled the generated `main` signature on all
three targets and probed that `ENTRY(_start)` pulls `_start` out of the
usrlib rlib (`e_entry` off `main` at 0x0); the M1 gate builds every app and
runs the integration suites on all three arches.

## Status

verified
