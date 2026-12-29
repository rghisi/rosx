#![cfg_attr(not(test), no_std)]

pub mod got;
pub mod llsc;
pub mod rom;

pub const TICK_IRQ: u32 = 6;

const WIRED_IRQ_LINES: u16 = 0x07ff;
pub const USER_IRQ_LINES: u16 = WIRED_IRQ_LINES & !(1u16 << TICK_IRQ);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wired_set_offers_the_cd_rom_line_and_refuses_the_tick() {
        assert_ne!(
            WIRED_IRQ_LINES & (1 << TICK_IRQ),
            0,
            "the tick line must be wired, else refusing it is vacuous"
        );
        assert_ne!(USER_IRQ_LINES & (1 << 2), 0, "the CD-ROM line must be offered");
        assert_eq!(USER_IRQ_LINES & (1 << TICK_IRQ), 0, "the tick line must stay refused");
        for irq in 11..=15 {
            assert_eq!(USER_IRQ_LINES & (1 << irq), 0, "irq {irq} is not wired");
        }
    }
}
