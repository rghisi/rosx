use crate::grant_table::{GrantRange, GrantTable};
use crate::handle::TaskHandle;
use crate::kernel_cell::KernelCell;
use crate::platform::io::{IoRange, IoSpace};
use crate::platform::portio::PortWidth;
use crate::ports::driven::ForRevokingIoGrants;
use system::error::ErrorCode;

const BLOCK_WORDS_MAX: usize = 32768;
const PORT_SPACE: usize = 0x10000;

impl GrantRange for IoRange {
    const RANGE_BUSY: ErrorCode = ErrorCode::IoRangeBusy;
    const GRANT_TABLE_FULL: ErrorCode = ErrorCode::IoGrantTableFull;
    const ACCESS_DENIED: ErrorCode = ErrorCode::IoAccessDenied;

    fn contains(self, requested: Self) -> bool {
        self.space == requested.space && self.contains(requested.base, requested.len)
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

pub(crate) struct IoAuthority {
    grants: KernelCell<GrantTable<IoRange>>,
    pool: &'static [IoRange],
}

impl IoAuthority {
    pub(crate) const fn new(pool: &'static [IoRange]) -> IoAuthority {
        IoAuthority {
            grants: KernelCell::new(GrantTable::new()),
            pool,
        }
    }

    pub(crate) fn acquire(
        &self,
        task: TaskHandle,
        raw_base: usize,
        raw_len: usize,
    ) -> Result<IoRange, ErrorCode> {
        if raw_len == 0 || raw_base.checked_add(raw_len).is_none() {
            return Err(ErrorCode::IoRequestInvalid);
        }
        let space = self.space_of(raw_base, raw_len)?;
        let grant = IoRange::new(space, raw_base, raw_len);
        self.grants.borrow_mut().acquire(task, grant)?;
        Ok(grant)
    }

    pub(crate) fn release(
        &self,
        task: TaskHandle,
        raw_base: usize,
        raw_len: usize,
    ) -> Result<(), ErrorCode> {
        if raw_len == 0 || raw_base.checked_add(raw_len).is_none() {
            return Err(ErrorCode::IoRequestInvalid);
        }
        let space = self.space_of(raw_base, raw_len)?;
        self.grants
            .borrow_mut()
            .release(task, IoRange::new(space, raw_base, raw_len))
    }

    pub(crate) fn authorize_single(
        &self,
        task: TaskHandle,
        raw_port: usize,
        raw_width: usize,
    ) -> Result<(u16, PortWidth), ErrorCode> {
        let (port, width) = validate_single(raw_port, raw_width)?;
        let last = port as usize + width.bytes() - 1;
        if self.covers_port(task, port as usize, last) {
            Ok((port, width))
        } else {
            Err(ErrorCode::IoAccessDenied)
        }
    }

    pub(crate) fn authorize_block(
        &self,
        task: TaskHandle,
        raw_port: usize,
        raw_count: usize,
    ) -> Result<(u16, usize), ErrorCode> {
        let (port, count) = validate_block(raw_port, raw_count)?;
        if self.covers_port(task, port as usize, port as usize + 1) {
            Ok((port, count))
        } else {
            Err(ErrorCode::IoAccessDenied)
        }
    }

    fn covers_port(&self, task: TaskHandle, base: usize, last: usize) -> bool {
        let len = last - base + 1;
        self.grants
            .borrow()
            .covers(task, IoRange::new(IoSpace::Port, base, len))
    }

    fn space_of(&self, base: usize, len: usize) -> Result<IoSpace, ErrorCode> {
        for entry in self.pool {
            if entry.contains(base, len) {
                return Ok(entry.space);
            }
        }
        Err(ErrorCode::IoRangeNotInPool)
    }
}

impl ForRevokingIoGrants for IoAuthority {
    fn revoke(&self, task: TaskHandle) {
        self.grants.borrow_mut().revoke(task);
    }
}

fn validate_single(raw_port: usize, raw_width: usize) -> Result<(u16, PortWidth), ErrorCode> {
    let Some(width) = PortWidth::from_bytes(raw_width) else {
        return Err(ErrorCode::IoRequestInvalid);
    };
    validate_span(raw_port, width.bytes())?;
    Ok((raw_port as u16, width))
}

fn validate_block(raw_port: usize, raw_count: usize) -> Result<(u16, usize), ErrorCode> {
    validate_span(raw_port, PortWidth::Word.bytes())?;
    if raw_count == 0 || raw_count > BLOCK_WORDS_MAX {
        return Err(ErrorCode::IoRequestInvalid);
    }
    Ok((raw_port as u16, raw_count))
}

fn validate_span(raw_port: usize, width_bytes: usize) -> Result<(), ErrorCode> {
    if raw_port >= PORT_SPACE || raw_port + width_bytes > PORT_SPACE {
        return Err(ErrorCode::IoRequestInvalid);
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::grant_table::GRANT_CAPACITY;
    use system::error::ERROR_BIT;

    const PRIMARY_BASE: usize = 0x1F0;
    const PRIMARY_LAST: usize = 0x1F7;
    const ALTERNATE_STATUS: usize = 0x3F6;
    const UART_BASE: usize = 0x1000_0000;
    const UART_LEN: usize = 0x100;
    const WIDE_WIDTH: usize = 3;
    const ONE_WORD: usize = 1;

    const ATA_POOL: &[IoRange] = &[
        IoRange::new(IoSpace::Port, PRIMARY_BASE, 0x8),
        IoRange::new(IoSpace::Port, ALTERNATE_STATUS, 0x1),
    ];
    const MIXED_POOL: &[IoRange] = &[
        IoRange::new(IoSpace::Port, PRIMARY_BASE, 0x8),
        IoRange::new(IoSpace::Memory, UART_BASE, UART_LEN),
    ];
    const PARTIAL_POOL: &[IoRange] =
        &[IoRange::new(IoSpace::Port, PRIMARY_BASE, 0x7)];
    const WIDE_POOL: &[IoRange] = &[
        IoRange::new(IoSpace::Port, 0x300, 0x1),
        IoRange::new(IoSpace::Port, 0x301, 0x1),
        IoRange::new(IoSpace::Port, 0x302, 0x1),
        IoRange::new(IoSpace::Port, 0x303, 0x1),
        IoRange::new(IoSpace::Port, 0x304, 0x1),
        IoRange::new(IoSpace::Port, 0x305, 0x1),
        IoRange::new(IoSpace::Port, 0x306, 0x1),
        IoRange::new(IoSpace::Port, 0x307, 0x1),
        IoRange::new(IoSpace::Port, 0x308, 0x1),
    ];
    const OVERLAPPING_POOL: &[IoRange] = &[
        IoRange::new(IoSpace::Port, 0x1F0, 0x11),
        IoRange::new(IoSpace::Port, 0x1FF, 0x12),
    ];
    const HIGH_POOL: &[IoRange] =
        &[IoRange::new(IoSpace::Memory, ERROR_BIT, 0x100)];

    fn task(index: u16, generation: u16) -> TaskHandle {
        TaskHandle::new(index, generation)
    }

    fn acquire_both(authority: &IoAuthority, handle: TaskHandle) {
        assert!(authority
            .acquire(handle, PRIMARY_BASE, PRIMARY_LAST - PRIMARY_BASE + 1)
            .is_ok());
        assert!(authority.acquire(handle, ALTERNATE_STATUS, 0x1).is_ok());
    }

    #[test]
    fn acquire_admits_pool_span_and_authorizes_both_ends() {
        let authority = IoAuthority::new(ATA_POOL);
        let handle = task(1, 0);
        acquire_both(&authority, handle);
        assert!(authority.authorize_single(handle, PRIMARY_BASE, 1).is_ok());
        assert!(authority.authorize_single(handle, PRIMARY_LAST, 1).is_ok());
        assert!(authority.authorize_single(handle, ALTERNATE_STATUS, 1).is_ok());
    }

    #[test]
    fn acquire_answers_the_granted_range_with_the_pools_space() {
        let authority = IoAuthority::new(MIXED_POOL);
        let handle = task(2, 0);
        assert_eq!(
            authority.acquire(handle, PRIMARY_BASE, 0x4).unwrap(),
            IoRange::new(IoSpace::Port, PRIMARY_BASE, 0x4)
        );
        assert_eq!(
            authority.acquire(handle, UART_BASE, UART_LEN).unwrap(),
            IoRange::new(IoSpace::Memory, UART_BASE, UART_LEN)
        );
    }

    #[test]
    fn acquire_subrange_of_a_pool_entry_is_admitted() {
        let authority = IoAuthority::new(ATA_POOL);
        let handle = task(3, 0);
        assert!(authority.acquire(handle, PRIMARY_BASE, 0x3).is_ok());
        assert!(authority.authorize_single(handle, PRIMARY_BASE + 2, 1).is_ok());
        assert_eq!(
            authority.authorize_single(handle, PRIMARY_BASE + 3, 1).unwrap_err(),
            ErrorCode::IoAccessDenied
        );
    }

    #[test]
    fn acquire_of_a_range_outside_the_pool_is_rejected() {
        let authority = IoAuthority::new(ATA_POOL);
        assert_eq!(
            authority.acquire(task(4, 0), 0x2F8, 0x1),
            Err(ErrorCode::IoRangeNotInPool)
        );
    }

    #[test]
    fn an_empty_pool_admits_no_grant_so_the_port_io_face_stays_unreached() {
        const EMPTY_POOL: &[IoRange] = &[];
        let authority = IoAuthority::new(EMPTY_POOL);
        assert_eq!(
            authority.acquire(task(5, 0), ALTERNATE_STATUS, 0x1),
            Err(ErrorCode::IoRangeNotInPool)
        );
        assert_eq!(
            authority.authorize_single(task(5, 0), ALTERNATE_STATUS, 1).unwrap_err(),
            ErrorCode::IoAccessDenied
        );
    }

    #[test]
    fn acquire_straddling_two_pool_entries_is_rejected() {
        let authority = IoAuthority::new(ATA_POOL);
        assert_eq!(
            authority.acquire(task(6, 0), PRIMARY_BASE, ALTERNATE_STATUS - PRIMARY_BASE + 1),
            Err(ErrorCode::IoRangeNotInPool)
        );
    }

    #[test]
    fn acquire_contained_in_two_pool_entries_is_admitted_by_the_first_entry() {
        let authority = IoAuthority::new(OVERLAPPING_POOL);
        assert_eq!(
            authority.acquire(task(7, 0), 0x1FF, 0x2),
            Ok(IoRange::new(IoSpace::Port, 0x1FF, 0x2))
        );
        assert!(authority.release(task(7, 0), 0x1FF, 0x2).is_ok());
    }

    #[test]
    fn the_first_containing_entry_names_the_space_when_two_differ() {
        const SHADOW_POOL: &[IoRange] = &[
            IoRange::new(IoSpace::Port, 0x1F0, 0x20),
            IoRange::new(IoSpace::Memory, 0x1FF, 0x12),
        ];
        let authority = IoAuthority::new(SHADOW_POOL);
        assert_eq!(
            authority.acquire(task(8, 0), 0x1FF, 0x2),
            Ok(IoRange::new(IoSpace::Port, 0x1FF, 0x2))
        );
        assert!(authority.authorize_single(task(8, 0), 0x1FF, 1).is_ok());
    }

    #[test]
    fn acquire_overlapping_another_tasks_grant_is_busy() {
        let authority = IoAuthority::new(ATA_POOL);
        acquire_both(&authority, task(8, 0));
        let rival = task(9, 0);
        assert_eq!(
            authority.acquire(rival, PRIMARY_BASE, 0x8),
            Err(ErrorCode::IoRangeBusy)
        );
        assert_eq!(
            authority.acquire(rival, PRIMARY_BASE + 4, 0x1),
            Err(ErrorCode::IoRangeBusy)
        );
    }

    #[test]
    fn acquire_by_the_holder_is_idempotent_for_covered_subranges() {
        let authority = IoAuthority::new(ATA_POOL);
        let handle = task(10, 0);
        assert!(authority.acquire(handle, PRIMARY_BASE, 0x8).is_ok());
        assert!(authority.acquire(handle, PRIMARY_BASE + 2, 0x3).is_ok());
        assert!(authority
            .acquire(handle, PRIMARY_BASE, PRIMARY_LAST - PRIMARY_BASE + 1)
            .is_ok());
        assert_eq!(
            authority.acquire(task(11, 0), PRIMARY_BASE, 0x8),
            Err(ErrorCode::IoRangeBusy)
        );
    }

    #[test]
    fn release_hands_the_range_to_the_next_holder() {
        let authority = IoAuthority::new(ATA_POOL);
        let holder = task(12, 0);
        let successor = task(13, 0);
        acquire_both(&authority, holder);
        assert!(authority.release(holder, ALTERNATE_STATUS, 0x1).is_ok());
        assert!(authority.acquire(successor, ALTERNATE_STATUS, 0x1).is_ok());
        assert_eq!(
            authority.authorize_single(holder, ALTERNATE_STATUS, 1).unwrap_err(),
            ErrorCode::IoAccessDenied
        );
        assert_eq!(
            authority.acquire(successor, PRIMARY_BASE, 0x8),
            Err(ErrorCode::IoRangeBusy)
        );
    }

    #[test]
    fn release_of_a_partial_or_foreign_span_is_denied() {
        let authority = IoAuthority::new(ATA_POOL);
        let holder = task(14, 0);
        let stranger = task(15, 0);
        acquire_both(&authority, holder);
        assert_eq!(
            authority.release(holder, PRIMARY_BASE, 0x3),
            Err(ErrorCode::IoAccessDenied)
        );
        assert_eq!(
            authority.release(stranger, PRIMARY_BASE, 0x8),
            Err(ErrorCode::IoAccessDenied)
        );
        assert!(authority.authorize_single(holder, PRIMARY_BASE, 1).is_ok());
    }

    #[test]
    fn release_of_a_range_the_pool_does_not_name_is_not_in_pool() {
        let authority = IoAuthority::new(ATA_POOL);
        assert_eq!(
            authority.release(task(16, 0), 0x2F8, 0x1),
            Err(ErrorCode::IoRangeNotInPool)
        );
    }

    #[test]
    fn two_windows_over_one_span_share_the_grant_and_the_first_release_ends_both() {
        let authority = IoAuthority::new(ATA_POOL);
        let holder = task(17, 0);
        assert!(authority.acquire(holder, PRIMARY_BASE, 0x8).is_ok());
        assert!(authority.acquire(holder, PRIMARY_BASE, 0x8).is_ok());
        assert!(authority.authorize_single(holder, PRIMARY_BASE, 1).is_ok());
        assert!(authority.release(holder, PRIMARY_BASE, 0x8).is_ok());
        assert_eq!(
            authority.authorize_single(holder, PRIMARY_BASE, 1).unwrap_err(),
            ErrorCode::IoAccessDenied
        );
        assert_eq!(
            authority.release(holder, PRIMARY_BASE, 0x8),
            Err(ErrorCode::IoAccessDenied)
        );
    }

    #[test]
    fn a_subspan_acquire_adds_no_entry_so_the_span_release_still_works() {
        let authority = IoAuthority::new(ATA_POOL);
        let holder = task(18, 0);
        assert!(authority.acquire(holder, PRIMARY_BASE, 0x8).is_ok());
        assert!(authority.acquire(holder, PRIMARY_BASE + 2, 0x3).is_ok());
        assert_eq!(
            authority.release(holder, PRIMARY_BASE + 2, 0x3),
            Err(ErrorCode::IoAccessDenied)
        );
        assert!(authority.authorize_single(holder, PRIMARY_BASE + 2, 1).is_ok());
        assert!(authority.release(holder, PRIMARY_BASE, 0x8).is_ok());
    }

    #[test]
    fn malformed_acquires_and_releases_are_invalid() {
        let authority = IoAuthority::new(ATA_POOL);
        let handle = task(17, 0);
        assert_eq!(
            authority.acquire(handle, PRIMARY_BASE, 0),
            Err(ErrorCode::IoRequestInvalid)
        );
        assert_eq!(
            authority.acquire(handle, usize::MAX, 2),
            Err(ErrorCode::IoRequestInvalid)
        );
        assert_eq!(
            authority.release(handle, PRIMARY_BASE, 0),
            Err(ErrorCode::IoRequestInvalid)
        );
    }

    #[test]
    fn a_memory_grant_does_not_authorize_a_port_access() {
        const PORT_NUMBERED_MEMORY_POOL: &[IoRange] =
            &[IoRange::new(IoSpace::Memory, 0x620, 0x10)];
        let authority = IoAuthority::new(PORT_NUMBERED_MEMORY_POOL);
        let handle = task(18, 0);
        assert!(authority.acquire(handle, 0x620, 0x10).is_ok());
        assert_eq!(
            authority.authorize_single(handle, 0x620, 1).unwrap_err(),
            ErrorCode::IoAccessDenied
        );
    }

    #[test]
    fn a_grant_at_the_top_of_the_address_space_has_no_error_bit_cap() {
        let authority = IoAuthority::new(HIGH_POOL);
        let handle = task(19, 0);
        assert!(authority.acquire(handle, ERROR_BIT, 0x10).is_ok());
        assert_eq!(
            authority.acquire(handle, ERROR_BIT + 0x100, 0x1),
            Err(ErrorCode::IoRangeNotInPool)
        );
    }

    #[test]
    fn single_access_straddling_grant_edge_is_denied() {
        let authority = IoAuthority::new(PARTIAL_POOL);
        let handle = task(20, 0);
        assert!(authority.acquire(handle, PRIMARY_BASE, 0x7).is_ok());
        assert_eq!(
            authority.authorize_single(handle, PRIMARY_BASE + 6, 4).unwrap_err(),
            ErrorCode::IoAccessDenied
        );
    }

    #[test]
    fn four_byte_access_fits_exactly_at_grant_end() {
        let authority = IoAuthority::new(ATA_POOL);
        let handle = task(21, 0);
        acquire_both(&authority, handle);
        assert!(authority.authorize_single(handle, 0x1F4, 4).is_ok());
        assert_eq!(
            authority.authorize_single(handle, 0x1F5, 4).unwrap_err(),
            ErrorCode::IoAccessDenied
        );
    }

    #[test]
    fn block_access_requires_grant_covering_the_word() {
        let authority = IoAuthority::new(PARTIAL_POOL);
        let handle = task(22, 0);
        assert!(authority.acquire(handle, PRIMARY_BASE, 0x3).is_ok());
        assert!(authority.authorize_block(handle, PRIMARY_BASE, ONE_WORD).is_ok());
        assert!(authority.authorize_block(handle, PRIMARY_BASE + 1, ONE_WORD).is_ok());
        assert_eq!(
            authority.authorize_block(handle, PRIMARY_BASE + 2, ONE_WORD).unwrap_err(),
            ErrorCode::IoAccessDenied
        );
        assert!(authority.authorize_block(handle, PRIMARY_BASE, BLOCK_WORDS_MAX).is_ok());
    }

    #[test]
    fn block_at_grant_end_reaches_beyond_the_grant() {
        let authority = IoAuthority::new(ATA_POOL);
        let handle = task(23, 0);
        acquire_both(&authority, handle);
        assert_eq!(
            authority.authorize_block(handle, PRIMARY_LAST, ONE_WORD).unwrap_err(),
            ErrorCode::IoAccessDenied
        );
    }

    #[test]
    fn ungranted_task_is_denied_every_access() {
        let authority = IoAuthority::new(ATA_POOL);
        acquire_both(&authority, task(24, 0));
        let outsider = task(25, 0);
        assert_eq!(
            authority.authorize_single(outsider, PRIMARY_BASE, 1).unwrap_err(),
            ErrorCode::IoAccessDenied
        );
        assert_eq!(
            authority.authorize_block(outsider, PRIMARY_BASE, ONE_WORD).unwrap_err(),
            ErrorCode::IoAccessDenied
        );
    }

    #[test]
    fn recycled_slot_with_new_generation_misses_the_grant() {
        let authority = IoAuthority::new(ATA_POOL);
        let dead = task(26, 3);
        assert!(authority.acquire(dead, PRIMARY_BASE, 0x8).is_ok());
        let reborn = task(26, 4);
        assert_eq!(
            authority.authorize_single(reborn, PRIMARY_BASE, 1).unwrap_err(),
            ErrorCode::IoAccessDenied
        );
        assert!(authority.authorize_single(dead, PRIMARY_BASE, 1).is_ok());
    }

    #[test]
    fn revoke_removes_every_entry_of_the_task_and_frees_them() {
        let authority = IoAuthority::new(MIXED_POOL);
        let holder = task(27, 0);
        let successor = task(28, 0);
        assert!(authority.acquire(holder, PRIMARY_BASE, 0x8).is_ok());
        assert!(authority.acquire(holder, UART_BASE, UART_LEN).is_ok());
        let face: &dyn ForRevokingIoGrants = &authority;
        face.revoke(holder);
        assert_eq!(
            authority.release(holder, PRIMARY_BASE, 0x8),
            Err(ErrorCode::IoAccessDenied)
        );
        assert!(authority.acquire(successor, PRIMARY_BASE, 0x8).is_ok());
        assert!(authority.acquire(successor, UART_BASE, UART_LEN).is_ok());
    }

    #[test]
    fn acquire_beyond_capacity_fails() {
        let authority = IoAuthority::new(WIDE_POOL);
        for index in 0..GRANT_CAPACITY {
            assert!(authority
                .acquire(task(30 + index as u16, 0), 0x300 + index, 0x1)
                .is_ok());
        }
        assert_eq!(
            authority.acquire(task(99, 0), 0x308, 0x1),
            Err(ErrorCode::IoGrantTableFull)
        );
    }

    #[test]
    fn a_full_table_still_answers_busy_before_capacity() {
        let authority = IoAuthority::new(WIDE_POOL);
        for index in 0..GRANT_CAPACITY {
            assert!(authority
                .acquire(task(40 + index as u16, 0), 0x300 + index, 0x1)
                .is_ok());
        }
        assert_eq!(
            authority.acquire(task(99, 0), 0x304, 0x1),
            Err(ErrorCode::IoRangeBusy)
        );
        assert_eq!(
            authority.acquire(task(99, 0), 0x308, 0x1),
            Err(ErrorCode::IoGrantTableFull)
        );
    }

    #[test]
    fn width_outside_one_two_four_is_invalid() {
        for raw_width in [0usize, WIDE_WIDTH, 8] {
            assert_eq!(
                validate_single(PRIMARY_BASE, raw_width).unwrap_err(),
                ErrorCode::IoRequestInvalid
            );
        }
        assert_eq!(PortWidth::from_bytes(1).unwrap().bytes(), 1);
        assert_eq!(PortWidth::from_bytes(2).unwrap().bytes(), 2);
        assert_eq!(PortWidth::from_bytes(4).unwrap().bytes(), 4);
    }

    #[test]
    fn block_count_bounds_reject_zero_and_overflow() {
        assert_eq!(
            validate_block(PRIMARY_BASE, 0).unwrap_err(),
            ErrorCode::IoRequestInvalid
        );
        assert_eq!(
            validate_block(PRIMARY_BASE, BLOCK_WORDS_MAX + 1).unwrap_err(),
            ErrorCode::IoRequestInvalid
        );
        assert!(validate_block(PRIMARY_BASE, BLOCK_WORDS_MAX).is_ok());
    }

    #[test]
    fn port_plus_width_wrap_or_beyond_is_invalid() {
        assert_eq!(
            validate_single(0x1_0000, 1).unwrap_err(),
            ErrorCode::IoRequestInvalid
        );
        assert_eq!(
            validate_single(0xFFFF, 2).unwrap_err(),
            ErrorCode::IoRequestInvalid
        );
        assert_eq!(
            validate_single(0xFFFE, 4).unwrap_err(),
            ErrorCode::IoRequestInvalid
        );
        assert!(validate_single(0xFFFC, 4).is_ok());
    }

    #[test]
    fn malformed_request_is_rejected_before_grant_consultation() {
        let authority = IoAuthority::new(ATA_POOL);
        let handle = task(50, 0);
        acquire_both(&authority, handle);
        assert_eq!(
            authority.authorize_single(handle, PRIMARY_BASE, WIDE_WIDTH).unwrap_err(),
            ErrorCode::IoRequestInvalid
        );
        assert_eq!(
            authority.authorize_block(handle, PRIMARY_BASE, 0).unwrap_err(),
            ErrorCode::IoRequestInvalid
        );
    }
}
