use crate::interrupts::clear_istat_bit;
use crate::virt::I_MASK;
use kernel::platform::interrupt::{InterruptController, InterruptError, Polarity, Result, TriggerMode};

pub struct PsxInterruptController;

impl InterruptController for PsxInterruptController {
    const MAX_IRQ: u32 = 15;
    const VECTOR_BASE: u8 = 0;
    const USER_LINES: u16 = psx::irq::USER_IRQ_LINES;

    fn new() -> Self {
        PsxInterruptController
    }

    fn configure(
        &mut self,
        irq: u32,
        _vector: u8,
        _trigger: TriggerMode,
        _polarity: Polarity,
    ) -> Result {
        if irq > Self::MAX_IRQ {
            return Err(InterruptError::InvalidIrq);
        }
        Ok(())
    }

    fn mask(&mut self, irq: u32) -> Result {
        if irq > Self::MAX_IRQ {
            return Err(InterruptError::InvalidIrq);
        }
        unsafe {
            let register = I_MASK as *mut u32;
            register.write_volatile(register.read_volatile() & !(1 << irq));
        }
        Ok(())
    }

    fn unmask(&mut self, irq: u32) -> Result {
        if irq > Self::MAX_IRQ {
            return Err(InterruptError::InvalidIrq);
        }
        unsafe {
            let register = I_MASK as *mut u32;
            register.write_volatile(register.read_volatile() | (1 << irq));
        }
        Ok(())
    }

    fn eoi(&mut self, irq: u32) {
        if irq <= Self::MAX_IRQ {
            clear_istat_bit(irq);
        }
    }
}
