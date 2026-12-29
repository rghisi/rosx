#![cfg_attr(not(test), no_std)]

pub mod ansi_parser;
#[cfg(not(test))]
pub mod debug_console;
#[cfg(not(test))]
pub mod port;
pub mod pool;
#[cfg(not(test))]
pub mod vga_buffer;

pub const PC_USER_IRQ_LINES: u16 = 0xfef8;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pc_set_keeps_the_reserved_lines_and_admits_the_rest() {
        assert_eq!(PC_USER_IRQ_LINES, 0xfef8);
        for irq in [0, 1, 2, 8] {
            assert_eq!(PC_USER_IRQ_LINES & (1 << irq), 0, "irq {irq} must stay refused");
        }
        for irq in [3, 4, 5, 6, 7, 9, 10, 11, 12, 13, 14, 15] {
            assert_ne!(PC_USER_IRQ_LINES & (1 << irq), 0, "irq {irq} must be offered");
        }
    }
}
