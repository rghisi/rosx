#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum IoSpace {
    Port,
    Memory,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct IoRange {
    pub space: IoSpace,
    pub base: usize,
    pub len: usize,
}

impl IoRange {
    pub const fn new(space: IoSpace, base: usize, len: usize) -> IoRange {
        IoRange { space, base, len }
    }

    pub(crate) fn contains(self, base: usize, len: usize) -> bool {
        let Some(self_end) = self.base.checked_add(self.len) else {
            return false;
        };
        let Some(requested_end) = base.checked_add(len) else {
            return false;
        };
        self.base <= base && requested_end <= self_end
    }
}
