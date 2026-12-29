pub const CDROM_IRQ: u32 = 2;
pub const TICK_IRQ: u32 = 6;

const WIRED_LINES: u16 = 0x07ff;

pub const USER_IRQ_LINES: u16 = WIRED_LINES & !(1 << TICK_IRQ);

#[cfg(test)]
mod tests {
    use super::{CDROM_IRQ, TICK_IRQ, USER_IRQ_LINES};

    #[test]
    fn the_cdrom_line_is_offered_and_the_tick_line_is_not() {
        assert_ne!(USER_IRQ_LINES & (1 << CDROM_IRQ), 0);
        assert_eq!(USER_IRQ_LINES & (1 << TICK_IRQ), 0);
    }
}
