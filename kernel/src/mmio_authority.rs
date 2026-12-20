use crate::handle::TaskHandle;
use crate::kernel_cell::KernelCell;
use crate::platform::mmio::MmioRange;
use crate::ports::driven::ForRevokingMmioGrants;
use system::error::{ErrorCode, ERROR_BIT};

const GRANT_CAPACITY: usize = 8;

#[derive(Copy, Clone)]
struct Grant {
    task: TaskHandle,
    base: usize,
    len: usize,
}

impl Grant {
    fn end(self) -> Option<usize> {
        self.base.checked_add(self.len)
    }

    fn overlaps(self, base: usize, len: usize) -> bool {
        let Some(self_end) = self.end() else {
            return false;
        };
        let Some(end) = base.checked_add(len) else {
            return false;
        };
        self.base < end && base < self_end
    }
}

struct GrantTable {
    entries: [Option<Grant>; GRANT_CAPACITY],
}

impl GrantTable {
    const fn new() -> GrantTable {
        GrantTable {
            entries: [None; GRANT_CAPACITY],
        }
    }

    fn acquire(&mut self, task: TaskHandle, base: usize, len: usize) -> Result<usize, ErrorCode> {
        if self
            .entries
            .iter()
            .flatten()
            .any(|held| held.task == task && held.base == base && held.len == len)
        {
            return Ok(base);
        }
        if self
            .entries
            .iter()
            .flatten()
            .any(|held| held.task != task && held.overlaps(base, len))
        {
            return Err(ErrorCode::MmioRangeBusy);
        }
        for slot in self.entries.iter_mut() {
            if slot.is_none() {
                *slot = Some(Grant { task, base, len });
                return Ok(base);
            }
        }
        Err(ErrorCode::MmioGrantTableFull)
    }

    fn release(&mut self, task: TaskHandle, base: usize, len: usize) -> Result<(), ErrorCode> {
        for slot in self.entries.iter_mut() {
            if matches!(slot, Some(held) if held.task == task && held.base == base && held.len == len) {
                *slot = None;
                return Ok(());
            }
        }
        Err(ErrorCode::MmioAccessDenied)
    }

    fn revoke(&mut self, task: TaskHandle) {
        for slot in self.entries.iter_mut() {
            if matches!(slot, Some(existing) if existing.task == task) {
                *slot = None;
            }
        }
    }
}

pub(crate) struct MmioAuthority {
    grants: KernelCell<GrantTable>,
    pool: &'static [MmioRange],
}

impl MmioAuthority {
    pub(crate) const fn new(pool: &'static [MmioRange]) -> MmioAuthority {
        MmioAuthority {
            grants: KernelCell::new(GrantTable::new()),
            pool,
        }
    }

    pub(crate) fn acquire(
        &self,
        task: TaskHandle,
        raw_base: usize,
        raw_len: usize,
    ) -> Result<usize, ErrorCode> {
        let (base, len) = validate(raw_base, raw_len)?;
        if base
            .checked_add(len)
            .is_none_or(|end| end >= ERROR_BIT)
        {
            return Err(ErrorCode::MmioRequestInvalid);
        }
        if !self.pool.iter().any(|entry| entry.contains(base, len)) {
            return Err(ErrorCode::MmioRangeNotInPool);
        }
        self.grants.borrow_mut().acquire(task, base, len)
    }

    pub(crate) fn release(
        &self,
        task: TaskHandle,
        raw_base: usize,
        raw_len: usize,
    ) -> Result<(), ErrorCode> {
        let (base, len) = validate(raw_base, raw_len)?;
        self.grants.borrow_mut().release(task, base, len)
    }
}

impl ForRevokingMmioGrants for MmioAuthority {
    fn revoke(&self, task: TaskHandle) {
        self.grants.borrow_mut().revoke(task);
    }
}

fn validate(raw_base: usize, raw_len: usize) -> Result<(usize, usize), ErrorCode> {
    if raw_len == 0 || raw_base.checked_add(raw_len).is_none() {
        return Err(ErrorCode::MmioRequestInvalid);
    }
    Ok((raw_base, raw_len))
}

#[cfg(test)]
mod tests {
    use super::*;

    const UART_BASE: usize = 0x1000_0000;
    const UART_LEN: usize = 0x100;
    const PLIC_BASE: usize = 0x0c00_0000;
    const PLIC_LEN: usize = 0x400;
    const POOL: &[MmioRange] = &[
        MmioRange::new(UART_BASE, UART_LEN),
        MmioRange::new(PLIC_BASE, PLIC_LEN),
    ];
    const PARTIAL_POOL: &[MmioRange] = &[MmioRange::new(UART_BASE, 0x40)];

    fn task(index: u16, generation: u16) -> TaskHandle {
        TaskHandle::new(index, generation)
    }

    #[test]
    fn acquire_admits_a_pool_span_and_answers_its_base() {
        let authority = MmioAuthority::new(POOL);
        assert_eq!(
            authority.acquire(task(1, 0), UART_BASE, UART_LEN),
            Ok(UART_BASE)
        );
        assert_eq!(
            authority.acquire(task(2, 0), PLIC_BASE, PLIC_LEN),
            Ok(PLIC_BASE)
        );
    }

    #[test]
    fn acquire_subrange_of_a_pool_entry_is_admitted() {
        let authority = MmioAuthority::new(POOL);
        assert_eq!(
            authority.acquire(task(3, 0), UART_BASE, 0x40),
            Ok(UART_BASE)
        );
    }

    #[test]
    fn acquire_of_a_range_outside_the_pool_is_rejected() {
        let authority = MmioAuthority::new(POOL);
        assert_eq!(
            authority.acquire(task(4, 0), 0x2000_0000, 0x10),
            Err(ErrorCode::MmioRangeNotInPool)
        );
    }

    #[test]
    fn acquire_straddling_the_pool_entry_end_is_rejected() {
        let authority = MmioAuthority::new(PARTIAL_POOL);
        assert_eq!(
            authority.acquire(task(5, 0), UART_BASE, UART_LEN),
            Err(ErrorCode::MmioRangeNotInPool)
        );
    }

    #[test]
    fn acquire_overlapping_another_tasks_grant_is_busy() {
        let authority = MmioAuthority::new(POOL);
        let holder = task(6, 0);
        let rival = task(7, 0);
        assert!(authority.acquire(holder, UART_BASE, UART_LEN).is_ok());
        assert_eq!(
            authority.acquire(rival, UART_BASE, UART_LEN),
            Err(ErrorCode::MmioRangeBusy)
        );
        assert_eq!(
            authority.acquire(rival, UART_BASE + 0x80, 0x80),
            Err(ErrorCode::MmioRangeBusy)
        );
    }

    #[test]
    fn adjacent_ranges_do_not_collide() {
        let authority = MmioAuthority::new(POOL);
        assert!(authority.acquire(task(8, 0), UART_BASE, 0x80).is_ok());
        assert!(authority
            .acquire(task(9, 0), UART_BASE + 0x80, 0x80)
            .is_ok());
    }

    #[test]
    fn acquire_by_the_holder_for_the_same_window_is_idempotent() {
        let authority = MmioAuthority::new(POOL);
        let handle = task(10, 0);
        assert!(authority.acquire(handle, UART_BASE, UART_LEN).is_ok());
        assert_eq!(
            authority.acquire(handle, UART_BASE, UART_LEN),
            Ok(UART_BASE)
        );
        assert_eq!(
            authority.acquire(task(11, 0), UART_BASE, UART_LEN),
            Err(ErrorCode::MmioRangeBusy)
        );
    }

    #[test]
    fn release_hands_the_window_to_the_next_holder() {
        let authority = MmioAuthority::new(POOL);
        let holder = task(12, 0);
        let successor = task(13, 0);
        assert!(authority.acquire(holder, UART_BASE, UART_LEN).is_ok());
        assert!(authority.release(holder, UART_BASE, UART_LEN).is_ok());
        assert!(authority.acquire(successor, UART_BASE, UART_LEN).is_ok());
    }

    #[test]
    fn release_of_a_partial_or_foreign_span_is_denied() {
        let authority = MmioAuthority::new(POOL);
        let holder = task(14, 0);
        let stranger = task(15, 0);
        assert!(authority.acquire(holder, UART_BASE, UART_LEN).is_ok());
        assert_eq!(
            authority.release(holder, UART_BASE, 0x40),
            Err(ErrorCode::MmioAccessDenied)
        );
        assert_eq!(
            authority.release(stranger, UART_BASE, UART_LEN),
            Err(ErrorCode::MmioAccessDenied)
        );
        assert!(authority.acquire(holder, UART_BASE, UART_LEN).is_ok());
    }

    #[test]
    fn acquire_beyond_capacity_fails() {
        let mut pool: Vec<MmioRange> = Vec::new();
        for index in 0..9 {
            pool.push(MmioRange::new(index * 0x1000, 0x10));
        }
        let pool: &[MmioRange] = leak_pool(&pool);
        let authority = MmioAuthority::new(pool);
        for index in 0..GRANT_CAPACITY {
            assert!(authority
                .acquire(task(20 + index as u16, 0), index * 0x1000, 0x10)
                .is_ok());
        }
        assert_eq!(
            authority.acquire(task(99, 0), GRANT_CAPACITY * 0x1000, 0x10),
            Err(ErrorCode::MmioGrantTableFull)
        );
    }

    #[test]
    fn a_full_table_still_answers_busy_before_capacity() {
        let mut pool: Vec<MmioRange> = Vec::new();
        for index in 0..9 {
            pool.push(MmioRange::new(index * 0x1000, 0x10));
        }
        let pool: &[MmioRange] = leak_pool(&pool);
        let authority = MmioAuthority::new(pool);
        for index in 0..GRANT_CAPACITY {
            assert!(authority
                .acquire(task(20 + index as u16, 0), index * 0x1000, 0x10)
                .is_ok());
        }
        assert_eq!(
            authority.acquire(task(99, 0), 0, 0x10),
            Err(ErrorCode::MmioRangeBusy)
        );
        assert_eq!(
            authority.acquire(task(99, 0), GRANT_CAPACITY * 0x1000, 0x10),
            Err(ErrorCode::MmioGrantTableFull)
        );
    }

    #[test]
    fn revoke_removes_every_window_of_the_task_and_frees_them() {
        let authority = MmioAuthority::new(POOL);
        let holder = task(16, 0);
        let successor = task(17, 0);
        assert!(authority.acquire(holder, UART_BASE, UART_LEN).is_ok());
        assert!(authority.acquire(holder, PLIC_BASE, PLIC_LEN).is_ok());
        let face: &dyn ForRevokingMmioGrants = &authority;
        face.revoke(holder);
        assert_eq!(
            authority.release(holder, UART_BASE, UART_LEN),
            Err(ErrorCode::MmioAccessDenied)
        );
        assert!(authority.acquire(successor, UART_BASE, UART_LEN).is_ok());
        assert!(authority.acquire(successor, PLIC_BASE, PLIC_LEN).is_ok());
    }

    #[test]
    fn zero_length_and_wrapping_requests_are_invalid() {
        let authority = MmioAuthority::new(POOL);
        let handle = task(18, 0);
        assert_eq!(
            authority.acquire(handle, UART_BASE, 0),
            Err(ErrorCode::MmioRequestInvalid)
        );
        assert_eq!(
            authority.acquire(handle, usize::MAX, 2),
            Err(ErrorCode::MmioRequestInvalid)
        );
        assert_eq!(
            authority.release(handle, UART_BASE, 0),
            Err(ErrorCode::MmioRequestInvalid)
        );
    }

    #[test]
    fn a_range_reaching_the_error_bit_is_refused_even_inside_the_pool() {
        let high_base: usize = ERROR_BIT - 0x40;
        let pool: &[MmioRange] = leak_pool(&[MmioRange::new(high_base, 0x80)]);
        let authority = MmioAuthority::new(pool);
        let handle = task(19, 0);
        assert_eq!(
            authority.acquire(handle, high_base, 0x80),
            Err(ErrorCode::MmioRequestInvalid)
        );
        assert_eq!(
            authority.acquire(handle, high_base, 0x30),
            Ok(high_base)
        );
    }

    fn leak_pool(entries: &[MmioRange]) -> &'static [MmioRange] {
        Box::leak(entries.to_vec().into_boxed_slice())
    }
}
