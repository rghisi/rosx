use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use memory_guarded::{PAGE_SIZE, PageGuard};
use rosx_boot_common::pagetable::{ENTRIES_PER_TABLE, PAGE_TABLE_BYTES};
use system::boot_info::HIGHER_HALF_OFFSET;
use x86_64::VirtAddr;
use x86_64::instructions::tlb;
use x86_64_generic::pagetable;

static TABLES_ROOT: AtomicU64 = AtomicU64::new(0);
static MAPPED_2MIB: AtomicUsize = AtomicUsize::new(0);
static LAST_GUARD_UNMAP: AtomicU64 = AtomicU64::new(u64::MAX);

#[derive(Default)]
pub struct X86PageGuard;

pub fn set_tables(root: u64, mapped_2mib: usize) {
    MAPPED_2MIB.store(mapped_2mib, Ordering::SeqCst);
    TABLES_ROOT.store(root, Ordering::SeqCst);
}

/// Accesses the reserved tables through their higher-half alias.
/// See docs/rationale/guarded-stack-memory.md.
fn table_context() -> Option<(u64, usize, &'static mut [u64])> {
    let root = TABLES_ROOT.load(Ordering::SeqCst);
    let mapped_2mib = MAPPED_2MIB.load(Ordering::SeqCst);
    if root == 0 || mapped_2mib == 0 {
        return None;
    }
    let bytes = pagetable::table_bytes(mapped_2mib).ok()?;
    let count = bytes / PAGE_TABLE_BYTES;
    let address = root.checked_add(HIGHER_HALF_OFFSET)?;
    let tables =
        unsafe { core::slice::from_raw_parts_mut(address as *mut u64, count * ENTRIES_PER_TABLE) };
    Some((root, mapped_2mib, tables))
}

fn physical_page(page: usize) -> Option<u64> {
    let page = page as u64;
    let physical = if page >= HIGHER_HALF_OFFSET {
        page.checked_sub(HIGHER_HALF_OFFSET)?
    } else {
        page
    };
    if physical & (PAGE_SIZE as u64 - 1) != 0 {
        None
    } else {
        Some(physical)
    }
}

fn physical_page_containing(address: u64) -> Option<u64> {
    let physical = if address >= HIGHER_HALF_OFFSET {
        address.checked_sub(HIGHER_HALF_OFFSET)?
    } else {
        address
    };
    Some(physical & !(PAGE_SIZE as u64 - 1))
}

fn aliases(physical: u64) -> Option<(VirtAddr, VirtAddr)> {
    let higher = physical.checked_add(HIGHER_HALF_OFFSET)?;
    Some((
        VirtAddr::try_new(physical).ok()?,
        VirtAddr::try_new(higher).ok()?,
    ))
}

fn change_page(page: usize, mapped: bool) -> bool {
    let Some(physical) = physical_page(page) else {
        return false;
    };
    let Some((identity, higher)) = aliases(physical) else {
        return false;
    };
    let Some((root, mapped_2mib, mut tables)) = table_context() else {
        return false;
    };
    if pagetable::set_page_mapped(&mut tables, root, mapped_2mib, physical, mapped).is_err() {
        return false;
    }
    if mapped {
        LAST_GUARD_UNMAP.store(u64::MAX, Ordering::SeqCst);
    } else {
        LAST_GUARD_UNMAP.store(physical, Ordering::SeqCst);
    }
    tlb::flush(identity);
    tlb::flush(higher);
    true
}

pub(crate) fn report_guard_fault(address: u64) {
    let Some(physical) = physical_page_containing(address) else {
        return;
    };
    let guard = LAST_GUARD_UNMAP.load(Ordering::SeqCst);
    if physical == guard {
        kernel::kprintln!("[MMU] guard unmap={physical:#x}");
    }
}

impl PageGuard for X86PageGuard {
    fn unmap(&self, page: usize) -> bool {
        change_page(page, false)
    }

    fn map(&self, page: usize) -> bool {
        change_page(page, true)
    }

    fn is_mapped(&self, page: usize) -> bool {
        let Some(physical) = physical_page(page) else {
            return false;
        };
        let Some((root, mapped_2mib, tables)) = table_context() else {
            return false;
        };
        pagetable::page_is_mapped(&tables, root, mapped_2mib, physical).unwrap_or(false)
    }
}

pub fn guard_boot_stack(address: usize) {
    assert!(
        X86PageGuard.unmap(address),
        "the boot stack guard page could not be unmapped"
    );
}
