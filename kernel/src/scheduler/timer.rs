use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use crate::handle::FutureHandle;

pub struct TimerManager {
    next: BTreeMap<u64, Vec<FutureHandle>>,
}

impl Default for TimerManager {
    fn default() -> Self {
        Self::new()
    }
}

impl TimerManager {
    pub fn new() -> Self {
        TimerManager {
            next: BTreeMap::new(),
        }
    }

    pub fn add_sleep(&mut self, now: u64, millis: u64, future_handle: FutureHandle) {
        let deadline = now.saturating_add(millis);
        self.next.entry(deadline).or_insert_with(Vec::new).push(future_handle)
    }

    pub fn pop_expired(&mut self, now: u64) -> Option<Vec<FutureHandle>> {
        let remaining = self.next.split_off(&(now + 1));
        let expired = core::mem::replace(&mut self.next, remaining);
        let handles: Vec<FutureHandle> = expired.into_values().flatten().collect();
        if handles.is_empty() { None } else { Some(handles) }
    }

    pub fn discard_futures(&mut self, handles: &[FutureHandle]) {
        for queued in self.next.values_mut() {
            queued.retain(|handle| !handles.contains(handle));
        }
        self.next.retain(|_, queued| !queued.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handle(index: u16) -> FutureHandle {
        FutureHandle::new(index, 0)
    }

    #[test]
    fn pop_expired_returns_none_when_empty() {
        let mut timer = TimerManager::new();
        assert!(timer.pop_expired(100).is_none());
    }

    #[test]
    fn pop_expired_returns_none_when_no_entries_are_due() {
        let mut timer = TimerManager::new();
        timer.add_sleep(0, 50, handle(1));
        assert!(timer.pop_expired(49).is_none());
    }

    #[test]
    fn pop_expired_returns_handle_exactly_at_deadline() {
        let mut timer = TimerManager::new();
        timer.add_sleep(0, 50, handle(1));
        let expired = timer.pop_expired(50);
        assert_eq!(expired, Some(alloc::vec![handle(1)]));
    }

    #[test]
    fn pop_expired_returns_handle_past_deadline() {
        let mut timer = TimerManager::new();
        timer.add_sleep(0, 10, handle(1));
        let expired = timer.pop_expired(100);
        assert_eq!(expired, Some(alloc::vec![handle(1)]));
    }

    #[test]
    fn pop_expired_removes_returned_handles_from_timer() {
        let mut timer = TimerManager::new();
        timer.add_sleep(0, 10, handle(1));
        timer.pop_expired(100);
        assert!(timer.pop_expired(100).is_none());
    }

    #[test]
    fn discard_futures_removes_named_handles_from_the_queue() {
        let mut timer = TimerManager::new();
        timer.add_sleep(0, 10, handle(1));
        timer.add_sleep(0, 10, handle(2));
        timer.add_sleep(0, 50, handle(3));

        timer.discard_futures(&[handle(1)]);

        let expired = timer.pop_expired(10).unwrap();
        assert_eq!(expired, alloc::vec![handle(2)]);
    }

    #[test]
    fn discard_futures_drops_deadlines_that_lose_their_last_handle() {
        let mut timer = TimerManager::new();
        timer.add_sleep(0, 10, handle(1));
        timer.add_sleep(0, 50, handle(2));

        timer.discard_futures(&[handle(1)]);

        assert!(timer.pop_expired(10).is_none());
        assert_eq!(timer.pop_expired(50), Some(alloc::vec![handle(2)]));
    }

    #[test]
    fn pop_expired_preserves_future_handles() {
        let mut timer = TimerManager::new();
        timer.add_sleep(0, 10, handle(1));
        timer.add_sleep(0, 100, handle(2));
        timer.pop_expired(50);
        let still_pending = timer.pop_expired(200);
        assert_eq!(still_pending, Some(alloc::vec![handle(2)]));
    }

    #[test]
    fn pop_expired_flattens_multiple_handles_at_same_deadline() {
        let mut timer = TimerManager::new();
        timer.add_sleep(0, 10, handle(1));
        timer.add_sleep(0, 10, handle(2));
        let mut expired = timer.pop_expired(10).unwrap();
        expired.sort_by_key(|h| h.index());
        assert_eq!(expired, alloc::vec![handle(1), handle(2)]);
    }

    #[test]
    fn pop_expired_flattens_handles_across_multiple_deadlines() {
        let mut timer = TimerManager::new();
        timer.add_sleep(0, 10, handle(1));
        timer.add_sleep(0, 20, handle(2));
        let mut expired = timer.pop_expired(20).unwrap();
        expired.sort_by_key(|h| h.index());
        assert_eq!(expired, alloc::vec![handle(1), handle(2)]);
    }

    #[test]
    fn add_sleep_saturates_the_deadline_instead_of_wrapping() {
        let mut timer = TimerManager::new();
        timer.add_sleep(u64::MAX - 5, 10, handle(1));
        timer.add_sleep(0, 50, handle(2));
        assert_eq!(timer.pop_expired(50), Some(alloc::vec![handle(2)]));
        assert!(timer.pop_expired(u64::MAX - 6).is_none());
    }

    #[test]
    fn add_sleep_with_zero_millis_is_due_at_the_same_now() {
        let mut timer = TimerManager::new();
        timer.add_sleep(1000, 0, handle(1));
        assert!(timer.pop_expired(999).is_none());
        assert_eq!(timer.pop_expired(1000), Some(alloc::vec![handle(1)]));
    }

    #[test]
    fn add_sleep_uses_now_as_base_for_deadline() {
        let mut timer = TimerManager::new();
        timer.add_sleep(1000, 50, handle(1));
        assert!(timer.pop_expired(1049).is_none());
        assert_eq!(timer.pop_expired(1050), Some(alloc::vec![handle(1)]));
    }
}
