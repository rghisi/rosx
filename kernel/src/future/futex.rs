use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::any::Any;
use crate::handle::FutureHandle;
use crate::task::TaskHandle;
use super::{CancelClass, Future, FutureOwner, FutureReport};
use system::error::ErrorCode;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FutexKey {
    pub(crate) owner: FutureOwner,
    pub(crate) address: usize,
}

impl FutexKey {
    pub(crate) fn new(owner: FutureOwner, address: usize) -> Self {
        Self { owner, address }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct FutexWaiter {
    pub(crate) future: FutureHandle,
    pub(crate) task: TaskHandle,
}

pub(crate) struct FutexTable {
    queues: BTreeMap<FutexKey, BTreeMap<u64, FutexWaiter>>,
    by_future: BTreeMap<FutureHandle, (FutexKey, u64)>,
    next_sequence: u64,
}

impl FutexTable {
    pub(crate) fn new() -> Self {
        Self {
            queues: BTreeMap::new(),
            by_future: BTreeMap::new(),
            next_sequence: 0,
        }
    }

    pub(crate) fn add(&mut self, key: FutexKey, waiter: FutexWaiter) {
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.wrapping_add(1);
        self.by_future.insert(waiter.future, (key, sequence));
        self.queues.entry(key).or_default().insert(sequence, waiter);
    }

    pub(crate) fn remove(&mut self, future: FutureHandle) {
        let Some((key, sequence)) = self.by_future.remove(&future) else {
            return;
        };
        let _ = self.remove_indexed(key, sequence);
    }

    pub(crate) fn remove_task(&mut self, task: TaskHandle) {
        let doomed: Vec<FutureHandle> = self
            .queues
            .values()
            .flat_map(|queue| queue.values())
            .filter(|waiter| waiter.task == task)
            .map(|waiter| waiter.future)
            .collect();
        for future in doomed {
            self.remove(future);
        }
    }

    pub(crate) fn remove_owner(&mut self, owner: FutureOwner) {
        let doomed: Vec<FutureHandle> = self
            .by_future
            .iter()
            .filter(|(_, (key, _))| key.owner == owner)
            .map(|(future, _)| *future)
            .collect();
        for future in doomed {
            self.remove(future);
        }
    }

    pub(crate) fn pop_first(&mut self, key: FutexKey) -> Option<FutexWaiter> {
        let waiter = {
            let queue = self.queues.get_mut(&key)?;
            let sequence = *queue.keys().next()?;
            queue.remove(&sequence)?
        };
        self.by_future.remove(&waiter.future);
        if self.queues.get(&key).is_some_and(|queue| queue.is_empty()) {
            self.queues.remove(&key);
        }
        Some(waiter)
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.by_future.len()
    }

    fn remove_indexed(&mut self, key: FutexKey, sequence: u64) -> Option<FutexWaiter> {
        let waiter = {
            let queue = self.queues.get_mut(&key)?;
            queue.remove(&sequence)?
        };
        if self.queues.get(&key).is_some_and(|queue| queue.is_empty()) {
            self.queues.remove(&key);
        }
        Some(waiter)
    }
}

pub(crate) struct FutexFuture {
    completed: bool,
    cancelled: bool,
    owner: TaskHandle,
}

impl FutexFuture {
    pub(crate) fn owned_by(owner: TaskHandle) -> Self {
        Self { completed: false, cancelled: false, owner }
    }
}

impl Future for FutexFuture {
    fn is_completed(&self) -> bool {
        self.completed || self.cancelled
    }

    fn owner(&self) -> TaskHandle {
        self.owner
    }

    fn complete(&mut self) {
        self.completed = true;
    }

    fn cancel_class(&self) -> CancelClass {
        CancelClass::Futex
    }

    fn cancel(&mut self) {
        self.cancelled = true;
    }

    fn report(&self) -> FutureReport {
        if self.cancelled {
            FutureReport::Failed(ErrorCode::FutureCancelled)
        } else {
            FutureReport::Nothing
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any + Send + Sync> {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::GroupId;

    fn future(index: u16) -> FutureHandle {
        FutureHandle::new(index, 0)
    }

    fn waiter(future_index: u16, task_index: u16) -> FutexWaiter {
        FutexWaiter {
            future: future(future_index),
            task: TaskHandle::new(task_index, 0),
        }
    }

    #[test]
    fn the_table_wakes_in_fifo_order_and_honours_the_count() {
        let key = FutexKey::new(FutureOwner::Group(GroupId::allocate()), 0x2000);
        let mut table = FutexTable::new();
        for index in 0..4 {
            table.add(key, waiter(index, index + 10));
        }

        assert_eq!(table.pop_first(key).unwrap().future, future(0));
        assert_eq!(table.pop_first(key).unwrap().future, future(1));
        assert_eq!(table.pop_first(key).unwrap().future, future(2));
        assert_eq!(table.pop_first(key).unwrap().future, future(3));
        assert!(table.pop_first(key).is_none());
    }

    #[test]
    fn removing_a_task_leaves_other_waiters_ordered() {
        let key = FutexKey::new(FutureOwner::Group(GroupId::allocate()), 0x2000);
        let mut table = FutexTable::new();
        table.add(key, waiter(0, 10));
        table.add(key, waiter(1, 11));
        table.add(key, waiter(2, 10));

        table.remove_task(TaskHandle::new(10, 0));

        assert_eq!(table.pop_first(key).unwrap().future, future(1));
        assert!(table.pop_first(key).is_none());
    }

    #[test]
    fn removing_an_owner_leaves_other_groups_untouched() {
        let doomed = FutureOwner::Group(GroupId::allocate());
        let live = FutureOwner::Group(GroupId::allocate());
        let doomed_key = FutexKey::new(doomed, 0x2000);
        let live_key = FutexKey::new(live, 0x2000);
        let mut table = FutexTable::new();
        table.add(doomed_key, waiter(0, 10));
        table.add(live_key, waiter(1, 11));

        table.remove_owner(doomed);

        assert_eq!(table.pop_first(doomed_key), None);
        assert_eq!(table.pop_first(live_key).unwrap().future, future(1));
    }

    #[test]
    fn a_full_bounded_waiter_set_drains_in_order() {
        let key = FutexKey::new(FutureOwner::Group(GroupId::allocate()), 0x2000);
        let mut table = FutexTable::new();
        for index in 0..1000 {
            table.add(key, waiter(index, index + 1000));
        }

        for index in 0..1000 {
            assert_eq!(table.pop_first(key).unwrap().future, future(index));
        }
        assert!(table.pop_first(key).is_none());
    }

    #[test]
    fn a_futex_future_reports_cancellation_and_completion() {
        let owner = TaskHandle::new(1, 0);
        let mut future = FutexFuture::owned_by(owner);
        assert!(!future.is_completed());
        assert_eq!(future.cancel_class(), CancelClass::Futex);
        future.complete();
        assert!(future.is_completed());
        assert_eq!(future.report(), FutureReport::Nothing);

        let mut cancelled = FutexFuture::owned_by(owner);
        cancelled.cancel();
        assert!(cancelled.is_completed());
        assert_eq!(cancelled.report(), FutureReport::Failed(ErrorCode::FutureCancelled));
    }
}
