use crate::handle::TaskHandle;
use system::error::ErrorCode;

pub(crate) const GRANT_CAPACITY: usize = 8;

pub(crate) trait GrantRange: Copy + PartialEq {
    const RANGE_BUSY: ErrorCode;
    const GRANT_TABLE_FULL: ErrorCode;
    const ACCESS_DENIED: ErrorCode;
    fn contains(self, requested: Self) -> bool;
    fn overlaps(self, other: Self) -> bool;
}

#[derive(Copy, Clone)]
struct Entry<R> {
    task: TaskHandle,
    range: R,
}

pub(crate) struct GrantTable<R: GrantRange> {
    entries: [Option<Entry<R>>; GRANT_CAPACITY],
}

impl<R: GrantRange> GrantTable<R> {
    pub(crate) const fn new() -> GrantTable<R> {
        GrantTable {
            entries: [None; GRANT_CAPACITY],
        }
    }

    pub(crate) fn acquire(&mut self, task: TaskHandle, range: R) -> Result<(), ErrorCode> {
        if self
            .entries
            .iter()
            .flatten()
            .any(|held| held.task == task && held.range.contains(range))
        {
            return Ok(());
        }
        if self
            .entries
            .iter()
            .flatten()
            .any(|held| held.task != task && held.range.overlaps(range))
        {
            return Err(R::RANGE_BUSY);
        }
        for slot in self.entries.iter_mut() {
            if slot.is_none() {
                *slot = Some(Entry { task, range });
                return Ok(());
            }
        }
        Err(R::GRANT_TABLE_FULL)
    }

    pub(crate) fn release(&mut self, task: TaskHandle, range: R) -> Result<(), ErrorCode> {
        for slot in self.entries.iter_mut() {
            if matches!(slot, Some(held) if held.task == task && held.range == range) {
                *slot = None;
                return Ok(());
            }
        }
        Err(R::ACCESS_DENIED)
    }

    pub(crate) fn revoke(&mut self, task: TaskHandle) {
        for slot in self.entries.iter_mut() {
            if matches!(slot, Some(existing) if existing.task == task) {
                *slot = None;
            }
        }
    }

    pub(crate) fn covers(&self, task: TaskHandle, range: R) -> bool {
        self.entries
            .iter()
            .flatten()
            .any(|held| held.task == task && held.range.contains(range))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Copy, Clone, PartialEq, Eq)]
    struct Span {
        base: usize,
        len: usize,
    }

    impl GrantRange for Span {
        const RANGE_BUSY: ErrorCode = ErrorCode::MmioRangeBusy;
        const GRANT_TABLE_FULL: ErrorCode = ErrorCode::MmioGrantTableFull;
        const ACCESS_DENIED: ErrorCode = ErrorCode::MmioAccessDenied;

        fn contains(self, requested: Self) -> bool {
            let Some(self_end) = self.base.checked_add(self.len) else {
                return false;
            };
            let Some(requested_end) = requested.base.checked_add(requested.len) else {
                return false;
            };
            self.base <= requested.base && requested_end <= self_end
        }

        fn overlaps(self, other: Self) -> bool {
            let Some(self_end) = self.base.checked_add(self.len) else {
                return false;
            };
            let Some(other_end) = other.base.checked_add(other.len) else {
                return false;
            };
            self.base < other_end && other.base < self_end
        }
    }

    fn task(index: u16, generation: u16) -> TaskHandle {
        TaskHandle::new(index, generation)
    }

    #[test]
    fn acquire_inserts_a_slot_and_covers_it_for_its_holder() {
        let mut table = GrantTable::<Span>::new();
        let holder = task(1, 0);
        assert!(table.acquire(holder, Span { base: 0x100, len: 0x10 }).is_ok());
        assert!(table.covers(holder, Span { base: 0x104, len: 0x4 }));
        assert!(!table.covers(task(2, 0), Span { base: 0x104, len: 0x4 }));
    }

    #[test]
    fn acquire_of_a_span_the_holder_already_covers_is_idempotent() {
        let mut table = GrantTable::<Span>::new();
        let holder = task(3, 0);
        assert!(table.acquire(holder, Span { base: 0x100, len: 0x40 }).is_ok());
        assert!(table.acquire(holder, Span { base: 0x110, len: 0x10 }).is_ok());
    }

    #[test]
    fn acquire_overlapping_another_tasks_span_is_busy() {
        let mut table = GrantTable::<Span>::new();
        assert!(table.acquire(task(4, 0), Span { base: 0x100, len: 0x40 }).is_ok());
        assert_eq!(
            table.acquire(task(5, 0), Span { base: 0x120, len: 0x10 }),
            Err(ErrorCode::MmioRangeBusy)
        );
        assert!(table.acquire(task(6, 0), Span { base: 0x140, len: 0x10 }).is_ok());
    }

    #[test]
    fn acquire_beyond_capacity_is_full_and_busy_still_wins_first() {
        let mut table = GrantTable::<Span>::new();
        for index in 0..GRANT_CAPACITY {
            assert!(table
                .acquire(task(10 + index as u16, 0), Span { base: index * 0x100, len: 0x10 })
                .is_ok());
        }
        assert_eq!(
            table.acquire(task(99, 0), Span { base: 0x100, len: 0x10 }),
            Err(ErrorCode::MmioRangeBusy)
        );
        assert_eq!(
            table.acquire(task(99, 0), Span { base: GRANT_CAPACITY * 0x100, len: 0x10 }),
            Err(ErrorCode::MmioGrantTableFull)
        );
    }

    #[test]
    fn release_needs_the_holders_exact_span() {
        let mut table = GrantTable::<Span>::new();
        let holder = task(11, 0);
        assert!(table.acquire(holder, Span { base: 0x100, len: 0x40 }).is_ok());
        assert_eq!(
            table.release(holder, Span { base: 0x100, len: 0x20 }),
            Err(ErrorCode::MmioAccessDenied)
        );
        assert_eq!(
            table.release(task(12, 0), Span { base: 0x100, len: 0x40 }),
            Err(ErrorCode::MmioAccessDenied)
        );
        assert!(table.release(holder, Span { base: 0x100, len: 0x40 }).is_ok());
        assert!(!table.covers(holder, Span { base: 0x100, len: 0x40 }));
    }

    #[test]
    fn revoke_clears_every_span_of_the_task() {
        let mut table = GrantTable::<Span>::new();
        let holder = task(13, 0);
        let successor = task(14, 0);
        assert!(table.acquire(holder, Span { base: 0x100, len: 0x40 }).is_ok());
        assert!(table.acquire(holder, Span { base: 0x200, len: 0x40 }).is_ok());
        table.revoke(holder);
        assert!(!table.covers(holder, Span { base: 0x100, len: 0x40 }));
        assert!(!table.covers(holder, Span { base: 0x200, len: 0x40 }));
        assert!(table.acquire(successor, Span { base: 0x100, len: 0x40 }).is_ok());
    }
}
