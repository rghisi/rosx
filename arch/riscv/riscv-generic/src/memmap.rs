use alloc::vec::Vec;

use crate::fdt::MemoryRegion;

pub fn free_spans(top: usize, cursor: usize, reserved: &[MemoryRegion]) -> Vec<(usize, usize)> {
    let mut regions: Vec<MemoryRegion> = reserved.to_vec();
    regions.sort_by_key(|region| region.start);
    let mut spans = Vec::new();
    let mut cursor = cursor;
    for region in regions {
        let start = region.start as usize;
        let end = start.saturating_add(region.size as usize);
        if region.size == 0 || start >= top || end <= cursor {
            continue;
        }
        if start > cursor {
            spans.push((cursor, start - cursor));
        }
        cursor = end;
    }
    if cursor < top {
        spans.push((cursor, top - cursor));
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(start: u64, size: u64) -> MemoryRegion {
        MemoryRegion { start, size }
    }

    #[test]
    fn a_region_that_straddles_the_cursor_advances_it_to_its_end() {
        let reserved = [region(100, 100), region(150, 150)];
        assert_eq!(free_spans(1000, 0, &reserved), vec![(0, 100), (300, 700)]);
        assert_eq!(free_spans(1000, 250, &reserved), vec![(300, 700)]);
    }

    #[test]
    fn overlapping_regions_never_yield_a_free_span_inside_them() {
        let reserved = [region(50, 400), region(100, 100), region(100, 300)];
        assert_eq!(free_spans(1000, 0, &reserved), vec![(0, 50), (450, 550)]);
    }

    #[test]
    fn an_unsorted_reserved_list_is_sorted_before_the_carve() {
        let reserved = [region(300, 100), region(100, 100)];
        assert_eq!(free_spans(1000, 0, &reserved), vec![(0, 100), (200, 100), (400, 600)]);
    }

    #[test]
    fn a_region_past_the_top_or_zero_sized_is_ignored() {
        let reserved = [region(200, 100), region(500, 0), region(900, 200)];
        assert_eq!(free_spans(1000, 0, &reserved), vec![(0, 200), (300, 600)]);
    }

    #[test]
    fn a_wrapping_region_size_leaves_only_the_span_before_it() {
        let reserved = [region(100, u64::MAX)];
        assert_eq!(free_spans(1000, 0, &reserved), vec![(0, 100)]);
    }

    #[test]
    fn an_empty_reserved_list_leaves_the_whole_tail_free() {
        assert_eq!(free_spans(1000, 400, &[]), vec![(400, 600)]);
        assert_eq!(free_spans(400, 400, &[]), Vec::<(usize, usize)>::new());
    }
}
