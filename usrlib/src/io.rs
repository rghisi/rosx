use crate::error::IoError;
use crate::syscall::Syscall;
use system::io::IoSpace;

pub struct IoWindow {
    base: usize,
    len: usize,
    space: IoSpace,
}

impl IoWindow {
    pub fn acquire(base: usize, len: usize) -> Result<Self, IoError> {
        let granted = Syscall::io_acquire(base, len)?;
        let space = IoSpace::from_raw(granted.space).ok_or(IoError::Invalid)?;
        Ok(IoWindow {
            base: granted.base,
            len,
            space,
        })
    }

    pub fn acquire_port(base: usize, len: usize) -> Result<Self, IoError> {
        let window = Self::acquire(base, len)?;
        if window.space == IoSpace::Port {
            Ok(window)
        } else {
            let _ = Syscall::io_release(window.base, window.len);
            Err(IoError::WrongSpace)
        }
    }

    pub fn acquire_memory(base: usize, len: usize) -> Result<Self, IoError> {
        let window = Self::acquire(base, len)?;
        if window.space == IoSpace::Memory {
            Ok(window)
        } else {
            let _ = Syscall::io_release(window.base, window.len);
            Err(IoError::WrongSpace)
        }
    }

    pub fn base(&self) -> usize {
        self.base
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn space(&self) -> IoSpace {
        self.space
    }

    fn register(&self, offset: usize, width: usize) -> Result<usize, IoError> {
        let end = offset.checked_add(width).ok_or(IoError::Invalid)?;
        if end > self.len || offset % width != 0 {
            return Err(IoError::Invalid);
        }
        let address = self.base + offset;
        if self.space == IoSpace::Port && address > u16::MAX as usize {
            return Err(IoError::Invalid);
        }
        Ok(address)
    }

    /// Volatile device-register read over a kernel-granted window; the
    /// caller proves the address sits inside the acquired window first. See
    /// docs/rationale/mmio-window-volatile-access.md.
    fn read_register<T: Copy>(address: usize) -> T {
        unsafe { (address as *const T).read_volatile() }
    }

    /// Volatile device-register write over a kernel-granted window; the
    /// caller proves the address sits inside the acquired window first. See
    /// docs/rationale/mmio-window-volatile-access.md.
    fn write_register<T: Copy>(address: usize, value: T) {
        unsafe { (address as *mut T).write_volatile(value) };
    }

    pub fn read8(&self, offset: usize) -> Result<u8, IoError> {
        Ok(self.read(offset, 1)? as u8)
    }

    pub fn read16(&self, offset: usize) -> Result<u16, IoError> {
        Ok(self.read(offset, 2)? as u16)
    }

    pub fn read32(&self, offset: usize) -> Result<u32, IoError> {
        self.read(offset, 4)
    }

    pub fn write8(&self, offset: usize, value: u8) -> Result<(), IoError> {
        self.write(offset, 1, value as u32)
    }

    pub fn write16(&self, offset: usize, value: u16) -> Result<(), IoError> {
        self.write(offset, 2, value as u32)
    }

    pub fn write32(&self, offset: usize, value: u32) -> Result<(), IoError> {
        self.write(offset, 4, value)
    }

    fn read(&self, offset: usize, width: usize) -> Result<u32, IoError> {
        let address = self.register(offset, width)?;
        match self.space {
            IoSpace::Port => {
                let value = Syscall::port_in(address as u16, width)?;
                Ok(value & Self::mask(width))
            }
            IoSpace::Memory => match width {
                1 => Ok(Self::read_register::<u8>(address) as u32),
                2 => Ok(Self::read_register::<u16>(address) as u32),
                _ => Ok(Self::read_register::<u32>(address)),
            },
        }
    }

    fn write(&self, offset: usize, width: usize, value: u32) -> Result<(), IoError> {
        let address = self.register(offset, width)?;
        match self.space {
            IoSpace::Port => {
                Syscall::port_out(address as u16, value as usize, width)?;
                Ok(())
            }
            IoSpace::Memory => {
                match width {
                    1 => Self::write_register::<u8>(address, value as u8),
                    2 => Self::write_register::<u16>(address, value as u16),
                    _ => Self::write_register::<u32>(address, value),
                };
                Ok(())
            }
        }
    }

    const fn mask(width: usize) -> u32 {
        if width == 4 {
            u32::MAX
        } else {
            (1u32 << (width * 8)) - 1
        }
    }
}

impl Drop for IoWindow {
    fn drop(&mut self) {
        let _ = Syscall::io_release(self.base, self.len);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use system::io::IoGrant;

    fn memory_window() -> IoWindow {
        IoWindow {
            base: 0x1000_0000,
            len: 0x100,
            space: IoSpace::Memory,
        }
    }

    fn port_window() -> IoWindow {
        IoWindow {
            base: 0x1F0,
            len: 0x8,
            space: IoSpace::Port,
        }
    }

    #[test]
    fn register_rejects_offsets_beyond_the_window() {
        let window = memory_window();
        assert_eq!(window.register(0xFF, 4), Err(IoError::Invalid));
        assert_eq!(window.register(0x40, 0x100), Err(IoError::Invalid));
        assert_eq!(window.register(usize::MAX, 1), Err(IoError::Invalid));
        assert_eq!(window.register(0, 0x100), Ok(0x1000_0000));
        assert_eq!(window.register(0xFC, 4), Ok(0x1000_00FC));
    }

    #[test]
    fn a_misaligned_offset_is_rejected_before_a_pointer_is_formed() {
        let window = memory_window();
        assert_eq!(window.register(0x1, 2), Err(IoError::Invalid));
        assert_eq!(window.register(0x1, 4), Err(IoError::Invalid));
        assert_eq!(window.register(0x3, 4), Err(IoError::Invalid));
        assert_eq!(window.register(0x2, 4), Err(IoError::Invalid));
        assert_eq!(window.register(0x0, 1), Ok(0x1000_0000));
        assert_eq!(window.register(0x4, 4), Ok(0x1000_0004));
    }

    #[test]
    fn a_port_window_refuses_an_address_outside_the_port_space() {
        let window = IoWindow {
            base: 0x1_0000,
            len: 0x10,
            space: IoSpace::Port,
        };
        assert_eq!(window.register(0, 1), Err(IoError::Invalid));
    }

    #[test]
    fn a_port_window_answers_its_in_space_addresses() {
        let window = port_window();
        assert_eq!(window.register(0, 1), Ok(0x1F0));
        assert_eq!(window.register(0x7, 1), Ok(0x1F7));
        assert_eq!(window.register(0x8, 1), Err(IoError::Invalid));
    }

    #[test]
    fn the_width_mask_covers_every_width() {
        assert_eq!(IoWindow::mask(1), 0xFF);
        assert_eq!(IoWindow::mask(2), 0xFFFF);
        assert_eq!(IoWindow::mask(4), u32::MAX);
    }

    #[test]
    fn the_grant_wire_values_match_the_plan() {
        assert_eq!(IoSpace::from_raw(0), Some(IoSpace::Port));
        assert_eq!(IoSpace::from_raw(1), Some(IoSpace::Memory));
        assert_eq!(IoSpace::from_raw(2), None);
        let grant = IoGrant { base: 0x1F0, space: 0 };
        assert_eq!(grant.base, 0x1F0);
    }
}
