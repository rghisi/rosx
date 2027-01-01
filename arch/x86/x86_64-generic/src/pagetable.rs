use rosx_boot_common::pagetable::{
    ENTRIES_PER_TABLE, HIGHER_HALF_PML4_INDEX, PAGE_TABLE_BYTES, PRESENT, WRITABLE, huge_page,
    HUGE_PAGE_2MIB,
};

pub const BASE_TABLE_COUNT: usize = 6;
pub const MAX_LEAF_TABLES: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableError {
    TooManyLeafTables,
    WrongTableCount,
    UnalignedRoot,
    UnalignedPage,
    PageOutsideMappedRam,
    AddressOverflow,
    WrongLeafTable,
    AlreadyMapped,
    NotMapped,
    NotLeafPage,
    WrongPageFrame,
}

struct PageLocation {
    entry: usize,
    directory_entry: usize,
    leaf_table: u64,
}

fn page_location(root: u64, page: u64, mapped_2mib: usize) -> Result<PageLocation, TableError> {
    let leaves = leaf_table_count(mapped_2mib)?;
    if root & (PAGE_TABLE_BYTES as u64 - 1) != 0 {
        return Err(TableError::UnalignedRoot);
    }
    if page & (PAGE_TABLE_BYTES as u64 - 1) != 0 {
        return Err(TableError::UnalignedPage);
    }
    let page_index = page / PAGE_TABLE_BYTES as u64;
    if page_index >= (leaves * ENTRIES_PER_TABLE) as u64 {
        return Err(TableError::PageOutsideMappedRam);
    }
    let leaf = page_index as usize / ENTRIES_PER_TABLE;
    let leaf_offset = (BASE_TABLE_COUNT + leaf) as u64 * PAGE_TABLE_BYTES as u64;
    let leaf_table = root
        .checked_add(leaf_offset)
        .ok_or(TableError::AddressOverflow)?;
    Ok(PageLocation {
        entry: (BASE_TABLE_COUNT + leaf) * ENTRIES_PER_TABLE
            + page_index as usize % ENTRIES_PER_TABLE,
        directory_entry: (2 + leaf / ENTRIES_PER_TABLE) * ENTRIES_PER_TABLE
            + leaf % ENTRIES_PER_TABLE,
        leaf_table,
    })
}

fn validate_page_context(
    tables: &[u64],
    location: &PageLocation,
    mapped_2mib: usize,
) -> Result<(), TableError> {
    let leaves = leaf_table_count(mapped_2mib)?;
    if tables.len() != (BASE_TABLE_COUNT + leaves) * ENTRIES_PER_TABLE {
        return Err(TableError::WrongTableCount);
    }
    let directory = tables[location.directory_entry];
    if directory & PRESENT == 0
        || directory & WRITABLE == 0
        || directory & HUGE_PAGE_2MIB != 0
        || directory & !0xFFF != location.leaf_table
    {
        return Err(TableError::WrongLeafTable);
    }
    Ok(())
}

pub fn page_entry(
    tables: &[u64],
    root: u64,
    mapped_2mib: usize,
    page: u64,
) -> Result<u64, TableError> {
    let location = page_location(root, page, mapped_2mib)?;
    validate_page_context(tables, &location, mapped_2mib)?;
    Ok(tables[location.entry])
}

pub fn page_is_mapped(
    tables: &[u64],
    root: u64,
    mapped_2mib: usize,
    page: u64,
) -> Result<bool, TableError> {
    let entry = page_entry(tables, root, mapped_2mib, page)?;
    if entry & PRESENT == 0 {
        return Ok(false);
    }
    if entry & HUGE_PAGE_2MIB != 0 {
        return Err(TableError::NotLeafPage);
    }
    if entry & !0xFFF != page {
        return Err(TableError::WrongPageFrame);
    }
    Ok(true)
}

pub fn set_page_mapped(
    tables: &mut [u64],
    root: u64,
    mapped_2mib: usize,
    page: u64,
    mapped: bool,
) -> Result<(), TableError> {
    let location = page_location(root, page, mapped_2mib)?;
    validate_page_context(tables, &location, mapped_2mib)?;
    let entry = tables[location.entry];
    if mapped {
        if entry != 0 {
            return Err(TableError::AlreadyMapped);
        }
        tables[location.entry] = page | PRESENT | WRITABLE;
    } else {
        if entry & PRESENT == 0 {
            return Err(TableError::NotMapped);
        }
        if entry & HUGE_PAGE_2MIB != 0 {
            return Err(TableError::NotLeafPage);
        }
        if entry & !0xFFF != page {
            return Err(TableError::WrongPageFrame);
        }
        tables[location.entry] = 0;
    }
    Ok(())
}

pub fn leaf_table_count(mapped_2mib: usize) -> Result<usize, TableError> {
    let count = mapped_2mib.max(1);
    if count > MAX_LEAF_TABLES {
        Err(TableError::TooManyLeafTables)
    } else {
        Ok(count)
    }
}

pub fn table_bytes(mapped_2mib: usize) -> Result<usize, TableError> {
    let leaves = leaf_table_count(mapped_2mib)?;
    Ok((BASE_TABLE_COUNT + leaves) * PAGE_TABLE_BYTES)
}

pub fn build_identity_tables(
    tables: &mut [u64],
    root: u64,
    mapped_2mib: usize,
    read_only: &[(u64, u64)],
) -> Result<(), TableError> {
    let leaves = leaf_table_count(mapped_2mib)?;
    let expected = (BASE_TABLE_COUNT + leaves) * ENTRIES_PER_TABLE;
    if tables.len() != expected {
        return Err(TableError::WrongTableCount);
    }
    if root & (PAGE_TABLE_BYTES as u64 - 1) != 0 {
        return Err(TableError::UnalignedRoot);
    }

    tables.fill(0);
    let pdpt = root + PAGE_TABLE_BYTES as u64;
    tables[0] = pdpt | PRESENT | WRITABLE;
    tables[HIGHER_HALF_PML4_INDEX] = pdpt | PRESENT | WRITABLE;

    for directory in 0..4 {
        let pd = root + (2 + directory) as u64 * PAGE_TABLE_BYTES as u64;
        tables[ENTRIES_PER_TABLE + directory] = pd | PRESENT | WRITABLE;
        let pd_start = (2 + directory) * ENTRIES_PER_TABLE;
        for entry in 0..ENTRIES_PER_TABLE {
            let page = (directory * ENTRIES_PER_TABLE + entry) as u64;
            tables[pd_start + entry] = huge_page(page as u32);
        }
    }

    for leaf in 0..leaves {
        let directory = leaf / ENTRIES_PER_TABLE;
        let entry = leaf % ENTRIES_PER_TABLE;
        let pd_start = (2 + directory) * ENTRIES_PER_TABLE;
        let pt = root + (BASE_TABLE_COUNT + leaf) as u64 * PAGE_TABLE_BYTES as u64;
        tables[pd_start + entry] = pt | PRESENT | WRITABLE;
        let pt_start = (BASE_TABLE_COUNT + leaf) * ENTRIES_PER_TABLE;
        for page in 0..ENTRIES_PER_TABLE {
            let address = (leaf * ENTRIES_PER_TABLE + page) as u64 * PAGE_TABLE_BYTES as u64;
            tables[pt_start + page] = if address == 0 {
                0
            } else {
                address | PRESENT | WRITABLE
            };
        }
    }

    let mapped_pages = leaves * ENTRIES_PER_TABLE;
    for &(start, end) in read_only {
        if end <= start {
            continue;
        }
        let first = start / PAGE_TABLE_BYTES as u64;
        let last = (end.saturating_add(PAGE_TABLE_BYTES as u64 - 1) / PAGE_TABLE_BYTES as u64)
            .min(mapped_pages as u64);
        for page in first..last {
            let leaf = page as usize / ENTRIES_PER_TABLE;
            let entry = page as usize % ENTRIES_PER_TABLE;
            tables[(BASE_TABLE_COUNT + leaf) * ENTRIES_PER_TABLE + entry] &= !WRITABLE;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: u64 = 0x0200_0000;

    fn empty_tables(leaves: usize) -> Vec<u64> {
        vec![0; (BASE_TABLE_COUNT + leaves) * ENTRIES_PER_TABLE]
    }

    #[test]
    fn low_ram_uses_leaf_tables_and_high_ram_keeps_huge_pages() {
        let mut tables = empty_tables(2);
        build_identity_tables(&mut tables, ROOT, 2, &[]).unwrap();

        assert_eq!(
            tables[0],
            ROOT + PAGE_TABLE_BYTES as u64 | PRESENT | WRITABLE
        );
        assert_eq!(
            tables[HIGHER_HALF_PML4_INDEX],
            ROOT + PAGE_TABLE_BYTES as u64 | PRESENT | WRITABLE
        );
        for leaf in 0..2 {
            let pd_entry =
                (2 + leaf / ENTRIES_PER_TABLE) * ENTRIES_PER_TABLE + leaf % ENTRIES_PER_TABLE;
            let pt = ROOT + (BASE_TABLE_COUNT + leaf) as u64 * PAGE_TABLE_BYTES as u64;
            assert_eq!(tables[pd_entry], pt | PRESENT | WRITABLE);
            let pt_start = (BASE_TABLE_COUNT + leaf) * ENTRIES_PER_TABLE;
            let expected = ((leaf * ENTRIES_PER_TABLE + 1) as u64 * PAGE_TABLE_BYTES as u64)
                | PRESENT
                | WRITABLE;
            assert_eq!(tables[pt_start + 1], expected);
        }
        assert_eq!(tables[BASE_TABLE_COUNT * ENTRIES_PER_TABLE], 0);
        assert_eq!(tables[2 * ENTRIES_PER_TABLE + 2] & (1 << 7), 1 << 7);
    }

    #[test]
    fn read_only_ranges_clear_write_permission_on_whole_pages() {
        let mut tables = empty_tables(1);
        build_identity_tables(&mut tables, ROOT, 1, &[(0x10_0000, 0x10_0001)]).unwrap();
        let pt = BASE_TABLE_COUNT * ENTRIES_PER_TABLE;

        assert_eq!(tables[pt + 0x100] & WRITABLE, 0);
        assert_eq!(tables[pt + 0x100] & PRESENT, PRESENT);
        assert_ne!(tables[pt + 0x101] & WRITABLE, 0);
        assert_eq!(tables[pt], 0);
    }

    #[test]
    fn table_size_and_validation_are_bounded() {
        assert_eq!(table_bytes(2).unwrap(), 8 * PAGE_TABLE_BYTES);
        assert_eq!(leaf_table_count(0).unwrap(), 1);
        assert_eq!(
            leaf_table_count(MAX_LEAF_TABLES + 1),
            Err(TableError::TooManyLeafTables)
        );

        let mut tables = empty_tables(1);
        assert_eq!(
            build_identity_tables(&mut tables, ROOT + 1, 1, &[]),
            Err(TableError::UnalignedRoot)
        );
        tables.pop();
        assert_eq!(
            build_identity_tables(&mut tables, ROOT, 1, &[]),
            Err(TableError::WrongTableCount)
        );
    }

    #[test]
    fn a_guard_page_can_be_unmapped_and_restored() {
        let mut tables = empty_tables(1);
        build_identity_tables(&mut tables, ROOT, 1, &[]).unwrap();
        let page = 3 * PAGE_TABLE_BYTES as u64;

        set_page_mapped(&mut tables, ROOT, 1, page, false).unwrap();
        assert!(!page_is_mapped(&tables, ROOT, 1, page).unwrap());
        assert_eq!(page_entry(&tables, ROOT, 1, page), Ok(0));

        set_page_mapped(&mut tables, ROOT, 1, page, true).unwrap();
        assert!(page_is_mapped(&tables, ROOT, 1, page).unwrap());
        assert_eq!(
            page_entry(&tables, ROOT, 1, page),
            Ok(page | PRESENT | WRITABLE)
        );
    }

    #[test]
    fn page_updates_reject_invalid_locations_and_frames() {
        let mut tables = empty_tables(1);
        build_identity_tables(&mut tables, ROOT, 1, &[]).unwrap();
        let page = 3 * PAGE_TABLE_BYTES as u64;

        assert_eq!(
            set_page_mapped(&mut tables, ROOT, 1, page + 1, false),
            Err(TableError::UnalignedPage)
        );
        assert_eq!(
            set_page_mapped(&mut tables, ROOT, 1, 2 * 1024 * 1024, false),
            Err(TableError::PageOutsideMappedRam)
        );
        assert_eq!(
            set_page_mapped(&mut tables, ROOT, 1, 0, false),
            Err(TableError::NotMapped)
        );

        let entry = BASE_TABLE_COUNT * ENTRIES_PER_TABLE + 3;
        tables[entry] = (page + PAGE_TABLE_BYTES as u64) | PRESENT | WRITABLE;
        assert_eq!(
            set_page_mapped(&mut tables, ROOT, 1, page, false),
            Err(TableError::WrongPageFrame)
        );
        assert_eq!(
            set_page_mapped(&mut tables, ROOT, 1, page, true),
            Err(TableError::AlreadyMapped)
        );
    }
}
