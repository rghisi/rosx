pub trait PortIo {
    fn read(&self, port: u16, width: PortWidth) -> u32;
    fn write(&self, port: u16, value: u32, width: PortWidth);
    fn read_words(&self, port: u16, destination: &mut [u16]);
    fn write_words(&self, port: u16, source: &[u16]);
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(usize)]
pub enum PortWidth {
    Byte = 1,
    Word = 2,
    DWord = 4,
}

impl PortWidth {
    pub fn from_bytes(raw: usize) -> Option<PortWidth> {
        match raw {
            1 => Some(PortWidth::Byte),
            2 => Some(PortWidth::Word),
            4 => Some(PortWidth::DWord),
            _ => None,
        }
    }

    pub const fn bytes(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct PortRange {
    pub base: u16,
    pub end: u16,
}

impl PortRange {
    pub const fn new(base: u16, end: u16) -> PortRange {
        PortRange { base, end }
    }

    pub(crate) fn contains(self, first: u16, last: u16) -> bool {
        u32::from(self.base) <= u32::from(first) && u32::from(last) <= u32::from(self.end)
    }
}

#[derive(Default)]
pub struct NoPortIo;

impl PortIo for NoPortIo {
    fn read(&self, _port: u16, _width: PortWidth) -> u32 {
        panic!("this platform has no port-I/O bus");
    }

    fn write(&self, _port: u16, _value: u32, _width: PortWidth) {
        panic!("this platform has no port-I/O bus");
    }

    fn read_words(&self, _port: u16, _destination: &mut [u16]) {
        panic!("this platform has no port-I/O bus");
    }

    fn write_words(&self, _port: u16, _source: &[u16]) {
        panic!("this platform has no port-I/O bus");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "no port-I/O bus")]
    fn no_port_io_read_refuses() {
        NoPortIo.read(0x3F8, PortWidth::Byte);
    }

    #[test]
    #[should_panic(expected = "no port-I/O bus")]
    fn no_port_io_write_refuses() {
        NoPortIo.write(0x3F8, 0, PortWidth::Byte);
    }

    #[test]
    #[should_panic(expected = "no port-I/O bus")]
    fn no_port_io_read_words_refuses() {
        let mut buffer = [0u16; 2];
        NoPortIo.read_words(0x3F8, &mut buffer);
    }

    #[test]
    #[should_panic(expected = "no port-I/O bus")]
    fn no_port_io_write_words_refuses() {
        NoPortIo.write_words(0x3F8, &[0u16; 2]);
    }
}
