use crate::fdt::MemoryRegion;

pub fn ram_top(start: u64, size: u64, address_max: u64) -> u64 {
    start.saturating_add(size).min(address_max)
}

pub fn free_spans(
    top: usize,
    cursor: usize,
    reserved: &[MemoryRegion],
    out: &mut [(usize, usize)],
) -> usize {
    let mut count = 0;
    let mut cursor = cursor;
    for region in reserved {
        let start = region.start as usize;
        let end = start.saturating_add(region.size as usize);
        if region.size == 0 || start >= top || end <= cursor {
            continue;
        }
        if start > cursor {
            if count == out.len() {
                break;
            }
            out[count] = (cursor, start - cursor);
            count += 1;
        }
        cursor = end;
    }
    if cursor < top && count < out.len() {
        out[count] = (cursor, top - cursor);
        count += 1;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(start: u64, size: u64) -> MemoryRegion {
        MemoryRegion { start, size }
    }

    fn spans(top: usize, cursor: usize, reserved: &[MemoryRegion]) -> Vec<(usize, usize)> {
        let mut out = [(0, 0); 16];
        let count = free_spans(top, cursor, reserved, &mut out);
        out[..count].to_vec()
    }

    #[test]
    fn the_ram_top_of_a_two_gib_machine_clamps_to_the_address_limit() {
        assert_eq!(ram_top(0x80000000, 2 * 1024 * 1024 * 1024, 0xffffffff), 0xffffffff);
    }

    #[test]
    fn the_ram_top_under_the_limit_is_the_plain_sum() {
        assert_eq!(ram_top(0x80000000, 256 * 1024 * 1024, 0xffffffff), 0x90000000);
    }

    #[test]
    fn the_ram_top_saturates_instead_of_wrapping() {
        assert_eq!(ram_top(u64::MAX, 1, u64::MAX), u64::MAX);
    }

    #[test]
    fn a_region_that_straddles_the_cursor_advances_it_to_its_end() {
        let reserved = [region(100, 100), region(150, 150)];
        assert_eq!(spans(1000, 0, &reserved), vec![(0, 100), (300, 700)]);
        assert_eq!(spans(1000, 250, &reserved), vec![(300, 700)]);
    }

    #[test]
    fn overlapping_regions_never_yield_a_free_span_inside_them() {
        let reserved = [region(50, 400), region(100, 100), region(100, 300)];
        assert_eq!(spans(1000, 0, &reserved), vec![(0, 50), (450, 550)]);
    }

    #[test]
    fn a_region_past_the_top_or_zero_sized_is_ignored() {
        let reserved = [region(200, 100), region(500, 0), region(900, 200)];
        assert_eq!(spans(1000, 0, &reserved), vec![(0, 200), (300, 600)]);
    }

    #[test]
    fn a_wrapping_region_size_leaves_only_the_span_before_it() {
        let reserved = [region(100, u64::MAX)];
        assert_eq!(spans(1000, 0, &reserved), vec![(0, 100)]);
    }

    #[test]
    fn an_empty_reserved_list_leaves_the_whole_tail_free() {
        assert_eq!(spans(1000, 400, &[]), vec![(400, 600)]);
        assert_eq!(spans(400, 400, &[]), Vec::<(usize, usize)>::new());
    }

    #[test]
    fn the_output_buffer_caps_the_span_count() {
        let reserved = [
            region(50, 10),
            region(100, 10),
            region(150, 10),
            region(200, 10),
        ];
        let mut out = [(0, 0); 2];
        let count = free_spans(1000, 0, &reserved, &mut out);
        assert_eq!(count, 2);
        assert_eq!(&out[..count], &[(0, 50), (60, 40)]);
    }

    #[test]
    fn a_reserved_region_covering_the_fdt_span_keeps_those_bytes_out_of_the_free_pool() {
        let fdt = region(400, 100);
        let covered = [region(fdt.start - 100, fdt.size + 200)];
        let got = spans(1000, 0, &covered);
        assert_eq!(got, vec![(0, 300), (600, 400)]);
        for &(start, size) in &got {
            let overlaps_fdt = start < (fdt.start + fdt.size) as usize
                && (start + size) > fdt.start as usize;
            assert!(!overlaps_fdt, "a free span reaches into the FDT: {start}+{size}");
        }
    }

    #[test]
    fn a_fdt_span_that_no_firmware_region_covers_lands_inside_a_free_span() {
        let reserved = [region(100, 50), region(700, 50)];
        let got = spans(1000, 0, &reserved);
        let fdt = (400usize, 500usize);
        assert!(
            got.iter()
                .any(|&(start, size)| start <= fdt.0 && start + size >= fdt.1),
            "the FDT span {fdt:?} is inside no free span: {got:?}"
        );
    }
}
