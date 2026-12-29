use crate::virt::{PLIC, S_CONTEXT, TIMER_IRQ};
use kernel::platform::interrupt::{InterruptController, InterruptError, Polarity, Result, TriggerMode};
use riscv_generic::plic::Plic;

pub struct PlicController {
    plic: Plic,
}

impl InterruptController for PlicController {
    const MAX_IRQ: u32 = 15;
    const VECTOR_BASE: u8 = 0;
    const USER_LINES: u16 = !(1u16 << TIMER_IRQ);

    fn new() -> Self {
        let plic = unsafe { Plic::new(PLIC) };
        let _ = plic.set_threshold(S_CONTEXT, 0);
        PlicController { plic }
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
        let _ = self.plic.disable(S_CONTEXT, irq);
        Ok(())
    }

    fn unmask(&mut self, irq: u32) -> Result {
        if irq > Self::MAX_IRQ {
            return Err(InterruptError::InvalidIrq);
        }
        let _ = self.plic.set_priority(irq, 1);
        let _ = self.plic.enable(S_CONTEXT, irq);
        Ok(())
    }

    fn eoi(&mut self, irq: u32) {
        let _ = self.plic.complete(S_CONTEXT, irq);
    }
}
