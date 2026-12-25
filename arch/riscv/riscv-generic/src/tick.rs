pub const fn wrapping_add(high: u32, low: u32, delta: u64) -> (u32, u32) {
    let sum = (low as u64).wrapping_add(delta);
    let carry = (sum >> 32) as u32;
    (high.wrapping_add(carry), sum as u32)
}

pub const fn le(a_high: u32, a_low: u32, b_high: u32, b_low: u32) -> bool {
    if a_high != b_high {
        a_high < b_high
    } else {
        a_low <= b_low
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_without_carry_keeps_the_high_word() {
        assert_eq!(wrapping_add(0x0000_0001, 0xFFFF_FFF0, 10), (1, 0xFFFF_FFFA));
        assert_eq!(wrapping_add(0x0000_0001, 0x0000_0010, 10), (1, 26));
    }

    #[test]
    fn add_with_carry_increments_the_high_word() {
        assert_eq!(wrapping_add(0x0000_0001, 0xFFFF_FFF8, 10), (2, 2));
        assert_eq!(wrapping_add(0x0000_0000, 0xFFFF_FFFF, 1), (1, 0));
    }

    #[test]
    fn add_wraps_the_whole_sixty_four_bits() {
        assert_eq!(wrapping_add(0xFFFF_FFFF, 0xFFFF_FFF0, 100), (0, 0x54));
    }

    #[test]
    fn add_takes_a_delta_wider_than_thirty_two_bits() {
        assert_eq!(wrapping_add(0, 0, 1 << 32), (1, 0));
        assert_eq!(wrapping_add(0, 0, (1 << 32) + 5), (1, 5));
    }

    #[test]
    fn le_compares_the_pair_as_one_sixty_four_bit_value() {
        assert!(le(0, 5, 0, 5));
        assert!(le(0, 4, 0, 5));
        assert!(!le(0, 6, 0, 5));
        assert!(le(1, 0, 1, 0));
        assert!(le(1, 0, 2, 0xFFFF_FFFF));
        assert!(!le(2, 0, 1, 0xFFFF_FFFF));
    }
}
