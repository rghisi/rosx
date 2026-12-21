#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct MmioRange {
    pub base: usize,
    pub len: usize,
}

impl MmioRange {
    pub const fn new(base: usize, len: usize) -> MmioRange {
        MmioRange { base, len }
    }

    pub(crate) fn contains(self, base: usize, len: usize) -> bool {
        let Some(end) = self.base.checked_add(self.len) else {
            return false;
        };
        let Some(requested_end) = base.checked_add(len) else {
            return false;
        };
        self.base <= base && requested_end <= end
    }
}
