pub const PRIORITY_BASE: usize = 0x0000;
pub const ENABLE_BASE: usize = 0x2000;
pub const ENABLE_STRIDE: usize = 0x80;
pub const THRESHOLD_BASE: usize = 0x200000;
pub const CLAIM_COMPLETE_OFFSET: usize = 0x0004;
pub const CONTEXT_STRIDE: usize = 0x1000;
pub const MAX_SOURCES: usize = 95;
pub const MAX_CONTEXTS: usize = 32;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum PlicError {
    SourceOutOfRange,
    ContextOutOfRange,
}

pub struct Plic {
    regs: *mut u8,
}

impl Plic {
    /// Wraps the PLIC's physical register frame; the pointer is only ever
    /// formed from the board's fixed base (`virt.rs`) and frame-bounded,
    /// checked offsets. See docs/rationale/riscv-machine-seams.md.
    ///
    /// # Safety
    /// `physical_base` must be the start of a live PLIC register frame.
    pub unsafe fn new(physical_base: usize) -> Plic {
        Plic { regs: physical_base as *mut u8 }
    }

    fn read(&self, offset: usize) -> u32 {
        debug_assert!(offset + 4 <= Self::frame_size());
        unsafe { (self.regs.cast::<u8>().add(offset) as *const u32).read_volatile() }
    }

    fn write(&self, offset: usize, value: u32) {
        debug_assert!(offset + 4 <= Self::frame_size());
        unsafe { (self.regs.cast::<u8>().add(offset) as *mut u32).write_volatile(value) };
    }

    const fn frame_size() -> usize {
        THRESHOLD_BASE + MAX_CONTEXTS * CONTEXT_STRIDE + 8
    }

    fn check_source(&self, source: u32) -> Result<(), PlicError> {
        if source == 0 || source as usize > MAX_SOURCES {
            return Err(PlicError::SourceOutOfRange);
        }
        Ok(())
    }

    fn check_context(&self, context: u32) -> Result<(), PlicError> {
        if context as usize >= MAX_CONTEXTS {
            return Err(PlicError::ContextOutOfRange);
        }
        Ok(())
    }

    pub fn set_priority(&self, source: u32, priority: u32) -> Result<(), PlicError> {
        self.check_source(source)?;
        self.write(PRIORITY_BASE + source as usize * 4, priority);
        Ok(())
    }

    pub fn enable(&self, context: u32, source: u32) -> Result<(), PlicError> {
        self.check_source(source)?;
        self.check_context(context)?;
        let offset = self.enable_offset(context, source);
        let bit = 1u32 << (source % 32);
        self.write(offset, self.read(offset) | bit);
        Ok(())
    }

    pub fn disable(&self, context: u32, source: u32) -> Result<(), PlicError> {
        self.check_source(source)?;
        self.check_context(context)?;
        let offset = self.enable_offset(context, source);
        let bit = 1u32 << (source % 32);
        self.write(offset, self.read(offset) & !bit);
        Ok(())
    }

    fn enable_offset(&self, context: u32, source: u32) -> usize {
        ENABLE_BASE + context as usize * ENABLE_STRIDE + (source as usize / 32) * 4
    }

    pub fn set_threshold(&self, context: u32, threshold: u32) -> Result<(), PlicError> {
        self.check_context(context)?;
        self.write(
            THRESHOLD_BASE + context as usize * CONTEXT_STRIDE,
            threshold,
        );
        Ok(())
    }

    pub fn claim(&self, context: u32) -> Result<u32, PlicError> {
        self.check_context(context)?;
        Ok(self.read(
            THRESHOLD_BASE + context as usize * CONTEXT_STRIDE + CLAIM_COMPLETE_OFFSET,
        ))
    }

    pub fn complete(&self, context: u32, source: u32) -> Result<(), PlicError> {
        self.check_source(source)?;
        self.check_context(context)?;
        self.write(
            THRESHOLD_BASE + context as usize * CONTEXT_STRIDE + CLAIM_COMPLETE_OFFSET,
            source,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Box<[u8]> {
        vec![0u8; Plic::frame_size()].into_boxed_slice()
    }

    #[test]
    fn priority_lands_in_its_source_slot() {
        let mut regs = frame();
        let plic = Plic { regs: regs.as_mut_ptr() };
        assert_eq!(plic.set_priority(10, 7), Ok(()));
        assert_eq!(u32::from_le_bytes(regs[40..44].try_into().unwrap()), 7);
    }

    #[test]
    fn enable_sets_the_source_bit_on_its_own_context_page() {
        let mut regs = frame();
        let plic = Plic { regs: regs.as_mut_ptr() };
        assert_eq!(plic.enable(1, 10), Ok(()));
        let s_word = u32::from_le_bytes(regs[ENABLE_BASE + ENABLE_STRIDE..ENABLE_BASE + ENABLE_STRIDE + 4].try_into().unwrap());
        assert_eq!(s_word, 1 << 10);
        assert_eq!(plic.enable(0, 10), Ok(()));
        let m_word = u32::from_le_bytes(regs[ENABLE_BASE..ENABLE_BASE + 4].try_into().unwrap());
        let s_word = u32::from_le_bytes(regs[ENABLE_BASE + ENABLE_STRIDE..ENABLE_BASE + ENABLE_STRIDE + 4].try_into().unwrap());
        assert_eq!(m_word, 1 << 10);
        assert_eq!(s_word, 1 << 10);
    }

    #[test]
    fn the_hart0_s_mode_uart_enable_lands_on_the_characterized_address() {
        let mut regs = frame();
        let plic = Plic { regs: regs.as_mut_ptr() };
        assert_eq!(plic.enable(1, 10), Ok(()));
        assert_eq!(u32::from_le_bytes(regs[0x2080..0x2084].try_into().unwrap()), 1 << 10);
    }

    #[test]
    fn sources_past_the_first_word_land_in_the_next_word_of_the_same_page() {
        let mut regs = frame();
        let plic = Plic { regs: regs.as_mut_ptr() };
        assert_eq!(plic.enable(1, 64), Ok(()));
        let word = u32::from_le_bytes(regs[ENABLE_BASE + ENABLE_STRIDE + 8..ENABLE_BASE + ENABLE_STRIDE + 12].try_into().unwrap());
        assert_eq!(word, 1 << 0);
    }

    #[test]
    fn disable_clears_only_its_own_contexts_bit() {
        let mut regs = frame();
        let plic = Plic { regs: regs.as_mut_ptr() };
        assert_eq!(plic.enable(0, 10), Ok(()));
        assert_eq!(plic.enable(1, 10), Ok(()));
        assert_eq!(plic.disable(1, 10), Ok(()));
        let m_word = u32::from_le_bytes(regs[ENABLE_BASE..ENABLE_BASE + 4].try_into().unwrap());
        let s_word = u32::from_le_bytes(regs[ENABLE_BASE + ENABLE_STRIDE..ENABLE_BASE + ENABLE_STRIDE + 4].try_into().unwrap());
        assert_eq!(m_word, 1 << 10);
        assert_eq!(s_word, 0);
        assert_eq!(plic.disable(0, 0), Err(PlicError::SourceOutOfRange));
    }

    #[test]
    fn threshold_and_claim_use_the_context_stride() {
        let mut regs = frame();
        let plic = Plic { regs: regs.as_mut_ptr() };
        assert_eq!(plic.set_threshold(1, 0), Ok(()));
        assert_eq!(plic.complete(1, 10), Ok(()));
        assert_eq!(plic.claim(1), Ok(10));
    }

    #[test]
    fn source_zero_and_oversized_sources_and_contexts_are_refused() {
        let mut regs = frame();
        let plic = Plic { regs: regs.as_mut_ptr() };
        assert_eq!(plic.set_priority(0, 1), Err(PlicError::SourceOutOfRange));
        assert_eq!(plic.set_priority(96, 1), Err(PlicError::SourceOutOfRange));
        assert_eq!(plic.enable(32, 10), Err(PlicError::ContextOutOfRange));
        assert_eq!(plic.claim(32), Err(PlicError::ContextOutOfRange));
        assert_eq!(plic.complete(1, 0), Err(PlicError::SourceOutOfRange));
        assert_eq!(plic.set_priority(95, 1), Ok(()));
        assert_eq!(plic.enable(31, 95), Ok(()));
    }
}
