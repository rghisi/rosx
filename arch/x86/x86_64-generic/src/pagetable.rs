use rosx_boot_common::pagetable::{
    ENTRIES_PER_TABLE, HIGHER_HALF_PML4_INDEX, PAGE_TABLE_BYTES, PRESENT, WRITABLE, huge_page,
};

pub const BASE_TABLE_COUNT: usize = 6;
pub const MAX_LEAF_TABLES: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableError {
    TooManyLeafTables,
    WrongTableCount,
    UnalignedRoot,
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

        assert_eq!(tables[0], ROOT + PAGE_TABLE_BYTES as u64 | PRESENT | WRITABLE);
        assert_eq!(
            tables[HIGHER_HALF_PML4_INDEX],
            ROOT + PAGE_TABLE_BYTES as u64 | PRESENT | WRITABLE
        );
        for leaf in 0..2 {
            let pd_entry = (2 + leaf / ENTRIES_PER_TABLE) * ENTRIES_PER_TABLE + leaf % ENTRIES_PER_TABLE;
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
}
