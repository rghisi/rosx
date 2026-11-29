use core::alloc::Layout;

use crate::memory::free_list_allocator::{AllocError, BlockOwner, FreeListAllocator};

pub(crate) type BlockResult = Result<*mut u8, AllocError>;

pub(crate) trait BlockSupplier {
    fn allocate_block(&mut self, layout: Layout, owner: BlockOwner) -> BlockResult;

    fn free_block(&mut self, pointer: *mut u8, align: usize);

    fn owns_pointer(&self, _pointer: *mut u8) -> bool {
        false
    }
}

impl BlockSupplier for FreeListAllocator {
    /// Tier 0 stamps the owner into the block header; exhaustion is
    /// `OutOfMemory`, never a panic. See docs/rationale/kernel-slab-heap.md.
    fn allocate_block(&mut self, layout: Layout, owner: BlockOwner) -> BlockResult {
        unsafe { self.allocate(layout, owner) }
    }

    /// Tier 0 validates the pointer against its regions and live list and
    /// leaks what it rejects. See docs/rationale/kernel-slab-heap.md.
    fn free_block(&mut self, pointer: *mut u8, align: usize) {
        unsafe { self.deallocate(pointer, align) }
    }

    fn owns_pointer(&self, pointer: *mut u8) -> bool {
        self.is_live_payload(pointer)
    }
}
