# User mutex guard

## Why this is hard

A mutex guard must provide mutable access to its protected value while other threads can only acquire the mutex after the guard is dropped. `UnsafeCell` is needed for that interior mutability, but Rust cannot prove that the atomic state word excludes concurrent guards. The guard stores only the mutex reference and a zero-sized `PhantomData<&mut T>` marker; it does not store a reference that could outlive the lock.

## Invariants relied on

- The state word has one winner: `FREE` can become `HELD`, and a held mutex becomes `CONTENDED` before a waiter sleeps.
- A guard is the only mutable access to the value. `Deref` and `DerefMut` derive references for their own borrows, and the phantom marker preserves the exclusive-access auto-trait bounds without storing a reference.
- The guard is dropped before another guard can be returned; `Condvar::wait` consumes it and reacquires a new guard.
- The backend is `Send + Sync`; the protected value is `Send`.
- A contended release wakes all registered waiters so a fast-path reacquisition cannot strand a sleeper.

## What breaks if changed

Removing the state exclusion, storing `&mut T` in the guard, or exposing a safe `value_mut(&self)` would permit aliases after lock release and data races. Waking only one waiter can lose the wake race when another thread takes the free state before the awakened waiter runs.

## Evidence

`cargo test -p usrlib` covers the uncontended path, contention and capacity retry, guard reacquisition, and notification counts. QEMU allocator and mixed-preemption suites exercise the production backend. PR review 5113294917 led to removing the stored `&mut T` and the safe `value_mut` alias; the two remaining unsafe dereferences are confined to `Deref` and `DerefMut`.

## Status

verified
