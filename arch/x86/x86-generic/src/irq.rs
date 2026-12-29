pub const PC_USER_IRQ_LINES: u16 = 0xfef8;

#[cfg(test)]
mod tests {
    use super::PC_USER_IRQ_LINES;

    #[test]
    fn the_pit_keyboard_cascade_and_rtc_lines_stay_in_the_kernel() {
        for irq in 0..16 {
            assert_eq!(
                PC_USER_IRQ_LINES & (1 << irq) == 0,
                [0, 1, 2, 8].contains(&irq),
                "irq {irq}"
            );
        }
    }
}
