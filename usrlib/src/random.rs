pub struct Pcg32 {
    state: u64,
    inc: u64,
}

const MULTIPLIER: u64 = 6364136223846793005;

impl Pcg32 {
    pub fn new(seed: u64, stream: u64) -> Pcg32 {
        let mut generator = Pcg32 {
            state: 0,
            inc: (stream << 1) | 1,
        };
        generator.step();
        generator.state = generator.state.wrapping_add(seed);
        generator.step();
        generator
    }

    pub fn next_u32(&mut self) -> u32 {
        let old_state = self.state;
        self.step();
        let xorshifted = (((old_state >> 18) ^ old_state) >> 27) as u32;
        let rotation = (old_state >> 59) as u32;
        xorshifted.rotate_right(rotation)
    }

    pub fn next_below(&mut self, bound: u32) -> u32 {
        if bound == 0 {
            return 0;
        }
        let threshold = bound.wrapping_neg() % bound;
        loop {
            let candidate = self.next_u32();
            if candidate >= threshold {
                return candidate % bound;
            }
        }
    }

    fn step(&mut self) {
        self.state = self.state.wrapping_mul(MULTIPLIER).wrapping_add(self.inc);
    }
}

#[cfg(test)]
mod tests {
    use super::Pcg32;

    #[test]
    fn the_reference_stream_matches_the_published_algorithm() {
        let mut generator = Pcg32::new(42, 54);
        let expected = [
            0xa15c_02b7,
            0x7b47_f409,
            0xba1d_3330,
            0x83d2_f293,
            0xbfa4_784b,
            0xcbed_606e,
        ];
        for value in expected {
            assert_eq!(generator.next_u32(), value);
        }
    }

    #[test]
    fn next_below_one_and_zero_are_both_zero() {
        let mut generator = Pcg32::new(1, 2);
        assert_eq!(generator.next_below(1), 0);
        assert_eq!(generator.next_below(0), 0);
    }

    #[test]
    fn next_below_seven_stays_below_the_bound_and_covers_every_value() {
        let mut generator = Pcg32::new(7, 9);
        let mut seen = [false; 7];
        for _ in 0..10_000 {
            let value = generator.next_below(7);
            assert!(value < 7);
            seen[value as usize] = true;
        }
        assert!(seen.iter().all(|hit| *hit));
    }

    #[test]
    fn different_seeds_give_different_first_outputs() {
        assert_ne!(
            Pcg32::new(1, 54).next_u32(),
            Pcg32::new(2, 54).next_u32()
        );
    }

    #[test]
    fn the_same_seed_twice_gives_the_same_sequence() {
        let mut first = Pcg32::new(123, 456);
        let mut second = Pcg32::new(123, 456);
        for _ in 0..100 {
            assert_eq!(first.next_u32(), second.next_u32());
        }
    }
}
