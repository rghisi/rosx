use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicU32, Ordering};
use crate::error::FutexError;
use crate::syscall::Syscall;

const FREE: u32 = 0;
const HELD: u32 = 1;
const CONTENDED: u32 = 2;

pub trait Futex: Send + Sync {
    fn wait(&self, word: &AtomicU32, expected: u32) -> Result<(), FutexError>;

    fn wake(&self, word: &AtomicU32, count: usize) -> Result<usize, FutexError>;

    fn yield_now(&self);
}

#[derive(Copy, Clone, Default)]
pub struct SyscallFutex;

impl Futex for SyscallFutex {
    fn wait(&self, word: &AtomicU32, expected: u32) -> Result<(), FutexError> {
        Syscall::futex_wait_blocking(word.as_ptr(), expected)
    }

    fn wake(&self, word: &AtomicU32, count: usize) -> Result<usize, FutexError> {
        Syscall::futex_wake(word.as_ptr(), count)
    }

    fn yield_now(&self) {
        Syscall::task_yield();
    }
}

pub struct Mutex<T, F = SyscallFutex> {
    state: AtomicU32,
    value: UnsafeCell<T>,
    futex: F,
}

/// The state word serializes every mutable access to `value`.
/// See docs/rationale/user-mutex-guard.md.
unsafe impl<T: Send, F: Futex> Sync for Mutex<T, F> {}

impl<T> Mutex<T, SyscallFutex> {
    pub const fn new(value: T) -> Self {
        Self::with_futex(value, SyscallFutex)
    }
}

impl<T, F> Mutex<T, F> {
    pub const fn with_futex(value: T, futex: F) -> Self {
        Self {
            state: AtomicU32::new(FREE),
            value: UnsafeCell::new(value),
            futex,
        }
    }
}

impl<T, F: Futex> Mutex<T, F> {
    pub fn lock(&self) -> MutexGuard<'_, T, F> {
        self.acquire();
        MutexGuard {
            mutex: self,
            marker: PhantomData,
        }
    }

    fn acquire(&self) {
        let mut state = self.state.load(Ordering::Acquire);
        loop {
            if state == FREE {
                match self.state.compare_exchange_weak(
                    FREE,
                    HELD,
                    Ordering::Acquire,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => return,
                    Err(actual) => state = actual,
                }
                continue;
            }
            if state == HELD {
                match self.state.compare_exchange_weak(
                    HELD,
                    CONTENDED,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                ) {
                    Ok(_) => {}
                    Err(actual) => {
                        state = actual;
                        continue;
                    }
                }
            }
            match self.futex.wait(&self.state, CONTENDED) {
                Ok(()) | Err(FutexError::ValueMismatch) => {
                    state = self.state.load(Ordering::Acquire);
                }
                Err(_) => {
                    self.futex.yield_now();
                    state = self.state.load(Ordering::Acquire);
                }
            }
        }
    }

    fn release(&self) {
        if self.state.swap(FREE, Ordering::Release) == CONTENDED {
            let _ = self.futex.wake(&self.state, usize::MAX);
        }
    }
}

pub struct MutexGuard<'a, T, F: Futex = SyscallFutex> {
    mutex: &'a Mutex<T, F>,
    marker: PhantomData<&'a mut T>,
}

impl<T, F: Futex> Deref for MutexGuard<'_, T, F> {
    type Target = T;

    /// The guard borrow keeps this shared reference ahead of lock release.
    /// See docs/rationale/user-mutex-guard.md.
    fn deref(&self) -> &T {
        unsafe { &*self.mutex.value.get() }
    }
}

impl<T, F: Futex> DerefMut for MutexGuard<'_, T, F> {
    /// The exclusive guard borrow keeps this mutable reference ahead of release.
    /// See docs/rationale/user-mutex-guard.md.
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.mutex.value.get() }
    }
}

impl<T, F: Futex> Drop for MutexGuard<'_, T, F> {
    fn drop(&mut self) {
        self.mutex.release();
    }
}

pub struct Condvar<F = SyscallFutex> {
    sequence: AtomicU32,
    futex: F,
}

impl Condvar<SyscallFutex> {
    pub const fn new() -> Self {
        Self::with_futex(SyscallFutex)
    }
}

impl<F> Condvar<F> {
    pub const fn with_futex(futex: F) -> Self {
        Self {
            sequence: AtomicU32::new(0),
            futex,
        }
    }
}

impl<F: Futex> Condvar<F> {
    pub fn wait<'a, T, M>(&self, guard: MutexGuard<'a, T, M>) -> MutexGuard<'a, T, M>
    where
        M: Futex,
    {
        let expected = self.sequence.load(Ordering::Acquire);
        let mutex = guard.mutex;
        drop(guard);
        loop {
            match self.futex.wait(&self.sequence, expected) {
                Ok(()) | Err(FutexError::ValueMismatch) => break,
                Err(_) => self.futex.yield_now(),
            }
        }
        mutex.lock()
    }

    pub fn notify_one(&self) {
        self.sequence.fetch_add(1, Ordering::AcqRel);
        let _ = self.futex.wake(&self.sequence, 1);
    }

    pub fn notify_all(&self) {
        self.sequence.fetch_add(1, Ordering::AcqRel);
        let _ = self.futex.wake(&self.sequence, usize::MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex as StdMutex;
    use std::vec::Vec;

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Call {
        Wait(usize, u32),
        Wake(usize, usize),
        Yield,
    }

    struct FakeState {
        calls: Vec<Call>,
        outcomes: VecDeque<Result<(), FutexError>>,
        release_on_wait: bool,
    }

    #[derive(Copy, Clone)]
    struct FakeFutex {
        state: &'static StdMutex<FakeState>,
    }

    impl FakeFutex {
        fn new() -> Self {
            Self::with_outcomes(Vec::new(), false)
        }

        fn with_outcomes(
            outcomes: Vec<Result<(), FutexError>>,
            release_on_wait: bool,
        ) -> Self {
            let state = Box::leak(Box::new(StdMutex::new(FakeState {
                calls: Vec::new(),
                outcomes: outcomes.into_iter().collect(),
                release_on_wait,
            })));
            Self { state }
        }

        fn calls(&self) -> Vec<Call> {
            self.state.lock().unwrap().calls.clone()
        }
    }

    impl Futex for FakeFutex {
        fn wait(&self, word: &AtomicU32, expected: u32) -> Result<(), FutexError> {
            let mut state = self.state.lock().unwrap();
            state.calls.push(Call::Wait(word.as_ptr() as usize, expected));
            let outcome = state.outcomes.pop_front().unwrap_or(Ok(()));
            let release = state.release_on_wait && outcome.is_ok();
            drop(state);
            if release {
                word.store(FREE, Ordering::Release);
            }
            outcome
        }

        fn wake(&self, word: &AtomicU32, count: usize) -> Result<usize, FutexError> {
            self.state
                .lock()
                .unwrap()
                .calls
                .push(Call::Wake(word.as_ptr() as usize, count));
            Ok(count)
        }

        fn yield_now(&self) {
            self.state.lock().unwrap().calls.push(Call::Yield);
        }
    }

    #[test]
    fn the_uncontended_mutex_path_makes_no_futex_call() {
        let fake = FakeFutex::new();
        let mutex = Mutex::with_futex(7, fake);
        {
            let mut guard = mutex.lock();
            *guard = 8;
        }
        assert_eq!(*mutex.lock(), 8);
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn contention_waits_and_a_contended_release_wakes_all() {
        let fake = FakeFutex::with_outcomes(Vec::new(), true);
        let mutex = Mutex::with_futex(5, fake);
        mutex.state.store(HELD, Ordering::Relaxed);
        {
            let mut guard = mutex.lock();
            *guard = 6;
            mutex.state.store(CONTENDED, Ordering::Relaxed);
        }
        assert_eq!(*mutex.lock(), 6);
        let calls = fake.calls();
        assert!(matches!(calls.first(), Some(Call::Wait(_, CONTENDED))));
        assert!(matches!(calls.get(1), Some(Call::Wake(_, count)) if *count == usize::MAX));
    }

    #[test]
    fn a_full_wait_registry_yields_and_retries_without_allocating() {
        let fake = FakeFutex::with_outcomes(
            vec![Err(FutexError::CapacityExhausted), Ok(())],
            true,
        );
        let mutex = Mutex::with_futex(11, fake);
        mutex.state.store(HELD, Ordering::Relaxed);
        let guard = mutex.lock();
        assert_eq!(*guard, 11);
        let calls = fake.calls();
        assert_eq!(calls.len(), 3);
        assert!(matches!(calls[0], Call::Wait(_, CONTENDED)));
        assert_eq!(calls[1], Call::Yield);
        assert!(matches!(calls[2], Call::Wait(_, CONTENDED)));
    }

    #[test]
    fn condvar_wait_reacquires_the_guard_after_a_changed_sequence() {
        let fake = FakeFutex::with_outcomes(vec![Err(FutexError::ValueMismatch)], false);
        let mutex = Mutex::with_futex(9, fake);
        let condvar = Condvar::with_futex(fake);
        let guard = mutex.lock();
        let guard = condvar.wait(guard);
        assert_eq!(*guard, 9);
        assert!(matches!(fake.calls().as_slice(), [Call::Wait(_, 0)]));
    }

    #[test]
    fn condvar_notifications_advance_the_sequence_and_choose_the_count() {
        let fake = FakeFutex::new();
        let condvar = Condvar::with_futex(fake);
        condvar.notify_one();
        condvar.notify_all();
        assert_eq!(condvar.sequence.load(Ordering::Relaxed), 2);
        let calls = fake.calls();
        assert!(matches!(calls[0], Call::Wake(_, 1)));
        assert!(matches!(calls[1], Call::Wake(_, count) if count == usize::MAX));
    }
}
