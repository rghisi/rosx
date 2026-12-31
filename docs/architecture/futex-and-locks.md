# Futex and locks

## Invariants

- `FutexWait` (syscall 52) and `FutexWake` (syscall 53) are the futex wire numbers approved by `plans/futex-locks.md`. `FutexWait` takes an address and an expected `u32`; `FutexWake` takes an address and a count.
- The kernel reads the word through `UserMemory`, including its null, range and `u32` alignment checks. A different value answers `FutexValueMismatch` (`0x0B01`) without registering a waiter. An invalid address answers `UserPointerInvalid`; registry exhaustion answers the existing `FutureCapacityExhausted`.
- `kernel/src/future/futex.rs` contains the pure waiter table. Its key is `(FutureOwner, address)`: a loaded-image program uses `FutureOwner::Group(group)`, so threads of one program share a key and different programs never do. `FutureOwner::Kernel` is the singleton key for kernel-owned callers.
- Waiters at one key are woken first in, first out. `FutexWake` answers the number of live waiters completed, at most the requested count; no waiter answers zero. A stale or dead entry is discarded without consuming the count.
- A waiter leaves the table when it is woken, cancelled, consumed, or its task or group ends. Task discard and last-member group reclamation use the existing future-registry teardown paths. A dead waiter cannot take a wake from a live one.
- A futex wait is a normal future: `WaitFuture` blocks on it, a waitset can hold it, and `FutureCancel` releases it. Futures remain notification-driven; there is no preemption-cycle polling.
- The future registry remains the only owner of future slots and their `FutureOwner` metadata. The futex table is an index of waiter handles and ordering state, not a second ownership authority.

## Design

`FutexWait` validates and reads the expected word at the syscall edge, then the production futures host registers a `FutexFuture` under the calling task and `current_group_owner()`. Registration and insertion into the table happen in one `FUTURE_SECTION` critical section. The returned handle is consumed by the ordinary `WaitFuture` path. `FutexWake` validates the word, looks up the caller's owner and address, and completes the selected futures through `FutureRegistry::futex_wake`; the ordinary notify and waitset cascade wake their waiters.

`FutexFuture` reports `Nothing` after a wake and `FutureCancelled` after cancellation. Its cancel class is `Futex`, so cancellation does not pass through the timer or IPC unlink routes. If a task is directly waiting on the future, cancellation stamps it and wakes that task. If it is attached to a waitset, cancellation also records the child event and wakes the set; an unattached, unwaited future is consumed immediately.

`usrlib::Syscall::futex_wait` returns an opaque `UserFutureHandle` or `FutexError`. `usrlib::Syscall::futex_wake` returns the wake count or `FutexError`. The wrappers carry no kernel identity or validation policy. The `usrlib::sync` mutex and condition variable, and the allocator's mutex integration, use this interface.

## Mutex and condition variable

`usrlib::sync::Mutex<T, F = SyscallFutex>` stores its protected value in `UnsafeCell` and its state in one `AtomicU32`: `FREE = 0`, `HELD = 1`, and `CONTENDED = 2`. The uncontended `FREE → HELD` compare-exchange returns a guard without a syscall. A waiter changes `HELD → CONTENDED` before waiting with expected value `CONTENDED`; a changed value retries the acquisition. A contended release changes the word to `FREE` and wakes all registered waiters. Waking all closes the race where a new fast-path locker could take the free word before a single awakened waiter runs. An uncontended release makes no futex call. The guard stores only the mutex reference and a zero-sized exclusive-access marker; `Deref` and `DerefMut` derive references for their own borrows, and `Drop` releases the state. `docs/rationale/user-mutex-guard.md` records the marker and the two unsafe dereferences and their evidence.

`Condvar` has an `AtomicU32` sequence word. `wait(guard)` loads the sequence, drops the guard, waits on that word, and reacquires the guard before returning. A changed sequence ends the wait so the caller can re-check its condition; registration-capacity and other wait failures yield and retry. `notify_one` advances the sequence and wakes one; `notify_all` advances it and wakes all. Callers must loop on their condition, as condition variables may wake spuriously or after a sequence change.

The user allocator stores `Binner` directly in `Mutex<Binner>`. Its old spinlock and separate `SharedBins` sync wrapper are gone. The allocation/free critical sections hold the guard; a futex registration-capacity failure yields and retries without calling the user allocator recursively.

## Cost and bounds

The mutex fast path is O(1) atomics with no futex call. A contended acquisition performs the futex wait cost above; a contended release performs one wake-all operation, O(W) table removals plus the existing wake cascade. A condition-variable wait is one sequence load plus the futex wait, and each notification is one atomic increment plus one or all wake operations. The allocator's create/release loop holds one guard and performs no futex operation while uncontended. x86_32 uses only 32-bit atomics and the same bounded algorithms; no new user-space instruction or atomic width is introduced.

The future arena has `FUTURE_SLOTS = 1024` entries and the task arena has at most 1024 slots. A wait performs an O(1) user-word read, an O(log F) future-arena registration and O(log F + log K + log W) table insertion, where F is the future-arena capacity, K is the number of occupied futex keys and W is the number of waiters at that key. A wake performs O(log F + log K + count (log F + log W)) table work, plus the existing notification and waitset cascade; stale entries are removed without increasing the answer. Handle removal is O(log F + log W). Task and owner bulk cleanup collect at most the live waiter set and remove each entry once, O(W log W), with W bounded by the future registry capacity.

Registration allocates the future slot and the table's ordered index entries; removal releases those entries. A wake allocates no futex-table entry. The create-one/release-one loop therefore does not rebuild a large unit. The bounded 1000-waiter drain test pins the FIFO walk; the registry-full test pins the 1024-slot refusal without a table insertion. x86_32 uses the same algorithms with 32-bit addresses and no new user-space instruction or atomic requirement; the M1 and M2 section sizes for both x86 kernels are recorded in `plans/futex-locks-impl.md`.

## Guest synchronization probe

`apps/syncprb` is the approved eight-byte x86 FAT stem for the plan's `syncprobe` probe; there is no alias and no FAT/LFN behavior change. Its `philosophers` case uses five threads and takes each pair of fork mutexes in global index order, with atomic holder checks and yields inside the critical sections. `smokers` uses a mutex-protected ingredient table and a condition variable: the agent serves a fixed pair sequence, each smoker consumes only its matching pair, and the table must return to empty. `buffer` uses two producers and two consumers over a four-item queue, with exact-once accounting for every item. `hang` blocks its main thread and two workers on a condition variable after printing `SYNCPROBE hang PASS`; Ctrl-C must tear down the whole program. The `tests-integration/tests/sync_probe.rs` suite guards each case with `requires_roster_app`, checks the PASS lines, and checks `ps` after the hang interrupt. The app is in the x86 and RISC-V rosters and is deliberately absent from `PSX_APPS`.
