# User mutex guard

## Why this is hard

A mutex guard must provide mutable access to its protected value while other threads can only acquire the mutex after the guard is dropped. `UnsafeCell` is needed for that interior mutability, but Rust cannot prove that the atomic state word excludes concurrent guards.

## Invariants relied on

- The state word has one winner: `FREE` can become `HELD`, and a held mutex becomes `CONTENDED` before a waiter sleeps.
- A guard is the only mutable reference to the value and is dropped before another guard can be returned.
- The backend is `Send + Sync`; the protected value is `Send`.
- A contended release wakes all registered waiters so a fast-path reacquisition cannot strand a sleeper.

## What breaks if changed

Removing the state exclusion or returning a second mutable reference would permit data races. Waking only one waiter can lose the wake race when another thread takes the free state before the awakened waiter runs.

## Evidence

`cargo test -p usrlib` covers the uncontended path, contention and capacity retry, guard reacquisition, and notification counts. QEMU allocator and mixed-preemption suites exercise the production backend.

## Status

verified
