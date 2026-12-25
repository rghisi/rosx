use core::alloc::Layout;
use core::ptr::NonNull;

use crate::platform::memory::MemoryModel;
use crate::task::GroupId;

pub(crate) struct ProgramMemory {
    pointer: NonNull<u8>,
    len: usize,
}

impl ProgramMemory {
    /// Stamps the zeroed block `BlockOwner::Group(group)`; it is freed only by the group's
    /// last-member sweep, never by this type. See docs/rationale/group-stamped-program-memory.md.
    pub(crate) fn allocate(
        memory: &'static dyn MemoryModel,
        group: GroupId,
        len: usize,
        align: usize,
    ) -> Option<ProgramMemory> {
        let layout = Layout::from_size_align(len, align).ok()?;
        let pointer = memory.allocate_image(layout, group)?;
        unsafe { core::slice::from_raw_parts_mut(pointer.as_ptr(), len).fill(0) };
        Some(ProgramMemory { pointer, len })
    }

    /// The block belongs to the allocator until the group sweep frees it; the view aliases it.
    /// See docs/rationale/group-stamped-program-memory.md.
    pub(crate) fn bytes_mut(&mut self) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.pointer.as_ptr(), self.len) }
    }

    pub(crate) fn base(&self) -> usize {
        self.pointer.addr().get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::test_blocks::{CountingBlocks, TestMemoryModel};
    use crate::platform::memory::{BlockStore, BlockTag};

    fn fake_blocks() -> &'static CountingBlocks {
        Box::leak(Box::new(CountingBlocks::new()))
    }

    fn model(blocks: &'static CountingBlocks) -> &'static dyn MemoryModel {
        Box::leak(Box::new(TestMemoryModel::new(blocks)))
    }

    #[test]
    fn allocate_stamps_group_owned_zeroed_page_aligned_memory() {
        let blocks = fake_blocks();
        let group = GroupId::allocate();
        assert_eq!(blocks.group_bytes(group), 0);

        let mut program = ProgramMemory::allocate(model(blocks), group, 8192, 4096).expect("allocate program memory");

        assert_eq!(program.base() % 4096, 0);
        assert!(program.bytes_mut().iter().all(|byte| *byte == 0));
        assert!(blocks.group_bytes(group) >= 8192);
        assert_eq!(blocks.tags(group), vec![BlockTag::Group(group)]);
    }

    #[test]
    fn the_group_sweep_reclaims_program_memory_and_writes_to_it() {
        let blocks = fake_blocks();
        let group = GroupId::allocate();
        let mut program = ProgramMemory::allocate(model(blocks), group, 4096, 16).expect("allocate program memory");
        program.bytes_mut()[0] = 0x5A;
        let swept = blocks.group_bytes(group);
        assert!(swept > 0);

        unsafe { blocks.sweep(group) };

        assert_eq!(blocks.group_bytes(group), 0);
    }

    #[test]
    fn an_allocation_larger_than_the_region_returns_none() {
        let blocks = fake_blocks();
        let group = GroupId::allocate();
        assert!(ProgramMemory::allocate(model(blocks), group, 1usize << 48, 4096).is_none());
        assert_eq!(blocks.group_bytes(group), 0);
    }
}
