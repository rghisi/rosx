use core::alloc::Layout;

use crate::memory::block_supplier::BlockSupplier;
use crate::memory::free_list_allocator::BlockOwner;
use crate::memory::slab_heap::{SlabHeap, realloc_same_class, small_class};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) struct PolicyStats {
    pub slab_pages: usize,
    pub slab_arenas: usize,
}

pub(crate) trait KernelMemoryAllocator {
    fn allocate<S: BlockSupplier>(&mut self, tier0: &mut S, layout: Layout) -> *mut u8;

    fn deallocate<S: BlockSupplier>(
        &mut self,
        tier0: &mut S,
        pointer: *mut u8,
        layout: Layout,
    );

    fn same_slot_resize(&self, _layout: &Layout, _new_size: usize) -> bool {
        false
    }

    /// Same-slot growth (when the policy offers it) keeps the pointer; every
    /// other size change routes an alloc-copy-free through the policy, so
    /// both ends follow the same tiers and a failed allocation leaves the
    /// original block intact. See docs/rationale/kernel-slab-heap.md.
    fn reallocate<S: BlockSupplier>(
        &mut self,
        tier0: &mut S,
        pointer: *mut u8,
        layout: Layout,
        new_size: usize,
    ) -> *mut u8 {
        if self.same_slot_resize(&layout, new_size) {
            return pointer;
        }
        let Ok(new_layout) = Layout::from_size_align(new_size, layout.align()) else {
            return core::ptr::null_mut();
        };
        let new_pointer = self.allocate(tier0, new_layout);
        if !new_pointer.is_null() {
            unsafe {
                core::ptr::copy_nonoverlapping(pointer, new_pointer, layout.size().min(new_size));
            }
            self.deallocate(tier0, pointer, layout);
        }
        new_pointer
    }

    fn stats(&self) -> PolicyStats;
}

pub(crate) struct KernelSlabAllocator {
    slab: SlabHeap,
}

impl KernelSlabAllocator {
    pub const fn new() -> Self {
        KernelSlabAllocator {
            slab: SlabHeap::new(),
        }
    }
}

impl KernelMemoryAllocator for KernelSlabAllocator {
    /// Requests that `small_class` covers are served from slab arenas grown
    /// out of Tier 0; every other request passes through to Tier 0 as a
    /// `BlockOwner::Kernel` block. See docs/rationale/kernel-slab-heap.md.
    fn allocate<S: BlockSupplier>(&mut self, tier0: &mut S, layout: Layout) -> *mut u8 {
        if small_class(&layout).is_none() {
            return tier0
                .allocate_block(layout, BlockOwner::Kernel)
                .unwrap_or(core::ptr::null_mut());
        }
        unsafe { self.slab.allocate(tier0, layout) }
    }

    /// Free routes by the same `small_class` predicate and nothing else:
    /// covered blocks belong to the slab, everything else to the supplier.
    /// See docs/rationale/kernel-slab-heap.md.
    fn deallocate<S: BlockSupplier>(
        &mut self,
        tier0: &mut S,
        pointer: *mut u8,
        layout: Layout,
    ) {
        if small_class(&layout).is_some() {
            unsafe { self.slab.deallocate(tier0, pointer, layout) };
        } else {
            tier0.free_block(pointer, layout.align());
        }
    }

    fn same_slot_resize(&self, layout: &Layout, new_size: usize) -> bool {
        realloc_same_class(layout, new_size)
    }

    fn stats(&self) -> PolicyStats {
        self.slab.stats()
    }
}
