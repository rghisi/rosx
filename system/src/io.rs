#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(usize)]
pub enum IoSpace {
    Port = 0,
    Memory = 1,
}

impl IoSpace {
    pub fn from_raw(raw: usize) -> Option<Self> {
        match raw {
            0 => Some(Self::Port),
            1 => Some(Self::Memory),
            _ => None,
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(C)]
pub struct IoGrant {
    pub base: usize,
    pub space: usize,
}
