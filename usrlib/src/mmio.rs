use crate::error::MmioError;
use crate::syscall::Syscall;

pub struct MmioWindow {
    base: usize,
    len: usize,
}

impl MmioWindow {
    pub fn acquire(base: usize, len: usize) -> Result<Self, MmioError> {
        let granted = Syscall::mmio_acquire(base, len)?;
        Ok(MmioWindow {
            base: granted,
            len,
        })
    }

    pub fn base(&self) -> usize {
        self.base
    }

    pub fn len(&self) -> usize {
        self.len
    }

    fn register(&self, offset: usize, width: usize) -> Result<usize, MmioError> {
        let end = offset.checked_add(width).ok_or(MmioError::Invalid)?;
        if end > self.len || offset % width != 0 {
            return Err(MmioError::Invalid);
        }
        Ok(self.base + offset)
    }

    /// Volatile device-register read over a kernel-granted MMIO window; the
    /// caller proves the address sits inside the acquired window first. See
    /// docs/rationale/mmio-window-volatile-access.md.
    fn read_register<T: Copy>(address: usize) -> T {
        unsafe { (address as *const T).read_volatile() }
    }

    /// Volatile device-register write over a kernel-granted MMIO window; the
    /// caller proves the address sits inside the acquired window first. See
    /// docs/rationale/mmio-window-volatile-access.md.
    fn write_register<T: Copy>(address: usize, value: T) {
        unsafe { (address as *mut T).write_volatile(value) };
    }

    pub fn read8(&self, offset: usize) -> Result<u8, MmioError> {
        Ok(Self::read_register(self.register(offset, 1)?))
    }

    pub fn read16(&self, offset: usize) -> Result<u16, MmioError> {
        Ok(Self::read_register(self.register(offset, 2)?))
    }

    pub fn read32(&self, offset: usize) -> Result<u32, MmioError> {
        Ok(Self::read_register(self.register(offset, 4)?))
    }

    pub fn write8(&self, offset: usize, value: u8) -> Result<(), MmioError> {
        Self::write_register(self.register(offset, 1)?, value);
        Ok(())
    }

    pub fn write16(&self, offset: usize, value: u16) -> Result<(), MmioError> {
        Self::write_register(self.register(offset, 2)?, value);
        Ok(())
    }

    pub fn write32(&self, offset: usize, value: u32) -> Result<(), MmioError> {
        Self::write_register(self.register(offset, 4)?, value);
        Ok(())
    }
}

impl Drop for MmioWindow {
    fn drop(&mut self) {
        let _ = Syscall::mmio_release(self.base, self.len);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_rejects_offsets_beyond_the_window() {
        let window = MmioWindow { base: 0x1000_0000, len: 0x100 };
        assert_eq!(window.register(0xFF, 4), Err(MmioError::Invalid));
        assert_eq!(window.register(0x40, 0x100), Err(MmioError::Invalid));
        assert_eq!(window.register(usize::MAX, 1), Err(MmioError::Invalid));
        assert_eq!(window.register(0, 0x100), Ok(0x1000_0000));
        assert_eq!(window.register(0xFC, 4), Ok(0x1000_00FC));
    }

    #[test]
    fn accessors_answer_the_same_rejection_without_touching_memory() {
        let window = MmioWindow { base: 0x1000_0000, len: 0x100 };
        assert_eq!(window.read8(0x100), Err(MmioError::Invalid));
        assert_eq!(window.read32(0xFF), Err(MmioError::Invalid));
        assert_eq!(window.write8(0x100, 0), Err(MmioError::Invalid));
        assert_eq!(window.write32(0xFF, 0), Err(MmioError::Invalid));
    }

    #[test]
    fn a_misaligned_offset_is_rejected_before_a_pointer_is_formed() {
        let window = MmioWindow { base: 0x1000_0000, len: 0x100 };
        assert_eq!(window.register(0x1, 2), Err(MmioError::Invalid));
        assert_eq!(window.register(0x1, 4), Err(MmioError::Invalid));
        assert_eq!(window.register(0x3, 4), Err(MmioError::Invalid));
        assert_eq!(window.register(0x2, 4), Err(MmioError::Invalid));
        assert_eq!(window.read32(0x1), Err(MmioError::Invalid));
        assert_eq!(window.write16(0x1, 0), Err(MmioError::Invalid));
        assert_eq!(window.register(0x0, 1), Ok(0x1000_0000));
        assert_eq!(window.register(0x4, 4), Ok(0x1000_0004));
    }
}
