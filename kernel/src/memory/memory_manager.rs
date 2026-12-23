use core::alloc::{GlobalAlloc, Layout};
use core::ptr;
use core::ptr::NonNull;

#[cfg(test)]
use core::sync::atomic::{AtomicBool, Ordering};

use crate::irq_guard::mask_interrupts;
use crate::kernel_cell::KernelCell;
use crate::memory::MemoryBlocks;
use crate::memory::free_list_allocator::{BlockOwner, FreeListAllocator};
use crate::memory::kernel_allocator::{KernelMemoryAllocator, KernelSlabAllocator};
use crate::ports::driven::ForGroupMemory;
use crate::task::GroupId;

#[cfg_attr(all(not(test), target_os = "none"), global_allocator)]
pub(crate) static MEMORY_MANAGER: MemoryManager = MemoryManager::new(KernelSlabAllocator::new());

#[cfg_attr(all(not(test), target_os = "none"), alloc_error_handler)]
pub fn alloc_error_handler(layout: Layout) -> ! {
    panic!("allocation error: {:?}", layout)
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) struct MemoryStats {
    pub total_bytes: usize,
    pub free_bytes: usize,
    pub largest_free_block: usize,
    pub free_block_count: usize,
}

pub(crate) struct MemoryManager<A: KernelMemoryAllocator = KernelSlabAllocator> {
    allocator: KernelCell<Option<FreeListAllocator>>,
    kernel_allocator: KernelCell<A>,
    memory_blocks: KernelCell<Option<MemoryBlocks>>,
}

impl<A: KernelMemoryAllocator> MemoryManager<A> {
    fn allocate_tagged(&self, layout: Layout, owner: BlockOwner) -> Option<NonNull<u8>> {
        let pointer = self.with_tiers(|tier0, _| unsafe { tier0.allocate(layout, owner) });
        NonNull::new(pointer.unwrap_or(ptr::null_mut()))
    }

    pub const fn new(kernel_allocator: A) -> Self {
        MemoryManager {
            allocator: KernelCell::new(None),
            kernel_allocator: KernelCell::new(kernel_allocator),
            memory_blocks: KernelCell::new(None),
        }
    }

    pub fn bootstrap(&self, memory_blocks: &MemoryBlocks) {
        *self.memory_blocks.borrow_mut() = Some(*memory_blocks);
        *self.allocator.borrow_mut() = Some(FreeListAllocator::new(memory_blocks));
    }

    fn with_tiers<R>(&self, run: impl FnOnce(&mut FreeListAllocator, &mut A) -> R) -> R {
        let _mask = mask_interrupts();
        let slot = self.allocator.borrow_mut();
        let tier0 = slot
            .as_mut()
            .expect("MemoryManager not bootstrapped");
        run(tier0, self.kernel_allocator.borrow_mut())
    }

    #[cfg(test)]
    pub(crate) fn ensure_test_memory() {
        static BOOTSTRAPPED: AtomicBool = AtomicBool::new(false);
        if BOOTSTRAPPED.swap(true, Ordering::SeqCst) {
            return;
        }
        let region = alloc::vec![0u8; 64 * 1024 * 1024].leak();
        let blocks = crate::memory::MemoryBlocks {
            blocks: core::array::from_fn(|i| {
                if i == 0 {
                    crate::memory::MemoryBlock::free(region.as_mut_ptr() as usize, region.len())
                } else {
                    crate::memory::MemoryBlock::free(0, 0)
                }
            }),
            count: 1,
        };
        MEMORY_MANAGER.bootstrap(&blocks);
    }

    pub(crate) fn stats(&self) -> MemoryStats {
        let _mask = mask_interrupts();
        let memory_blocks = self.memory_blocks.borrow();
        let memory_blocks = memory_blocks.as_ref().expect("MemoryManager not bootstrapped");
        let mut total_bytes = 0usize;
        for i in 0..memory_blocks.count {
            total_bytes += memory_blocks.blocks[i].size;
        }
        let allocator = self.allocator.borrow();
        let free_list = allocator
            .as_ref()
            .expect("MemoryManager not bootstrapped")
            .stats();
        MemoryStats {
            total_bytes,
            free_bytes: free_list.free_bytes,
            largest_free_block: free_list.largest_free_block,
            free_block_count: free_list.free_block_count,
        }
    }

    pub(crate) fn release_held(&self) -> usize {
        self.with_tiers(|tier0, _| {
            let returned = tier0.release_held();
            if let Some(memory_blocks) = self.memory_blocks.borrow_mut().as_mut() {
                for i in 0..memory_blocks.count {
                    if memory_blocks.blocks[i].use_ == crate::memory::BlockUse::Held {
                        memory_blocks.blocks[i].use_ = crate::memory::BlockUse::Free;
                    }
                }
            }
            returned
        })
    }

    #[cfg(not(test))]
    pub(crate) fn print_config(&self) {
        let memory_blocks = self.memory_blocks.borrow();
        let memory_blocks = memory_blocks.as_ref().expect("MemoryManager not bootstrapped");
        let mut total_size: usize = 0;
        for i in 0..memory_blocks.count {
            let block = &memory_blocks.blocks[i];
            let end = block.start + block.size;
            crate::kprintln!(
                "[MEMORY] Region: 0x{:x}-0x{:x} ({} KB)",
                block.start,
                end,
                block.size / 1024
            );
            total_size += block.size;
        }
        crate::kprintln!("[MEMORY] Total: {} MB", total_size / (1024 * 1024));
    }
}

/// Safety: the kernel runs one CPU in lockstep and every routed path borrows
/// the tiers inside `with_tiers`, whose `mask_interrupts` guard covers the
/// whole body — the same discipline that lets `KernelCell` claim `Sync`;
/// moving the manager between borrow sites cannot race with a borrow of it.
/// See docs/rationale/kernel-manager-send.md.
unsafe impl<A: KernelMemoryAllocator> Send for MemoryManager<A> {}

impl<A: KernelMemoryAllocator> ForGroupMemory for MemoryManager<A> {
    fn allocate_image(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>> {
        self.allocate_tagged(layout, BlockOwner::Group(group.value()))
    }

    fn allocate_stack(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>> {
        self.allocate_tagged(layout, BlockOwner::Stack(group.value()))
    }

    fn allocate_heap(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>> {
        self.allocate_tagged(layout, BlockOwner::Group(group.value()))
    }

    /// Safety: the block came from `allocate_image`, `allocate_stack` or
    /// `allocate_heap` with exactly this layout; the Tier 0 ledger still
    /// rejects a pointer it does not own.
    /// See docs/rationale/kernel-slab-heap.md.
    unsafe fn free_owned(&self, block: NonNull<u8>, layout: Layout) {
        self.with_tiers(|tier0, _| unsafe { tier0.deallocate(block.as_ptr(), layout.align()) });
    }

    /// Safety: the group has no live member and no borrow into its blocks
    /// survives the sweep. See docs/rationale/group-stamped-program-memory.md.
    unsafe fn sweep_group(&self, group: GroupId) {
        self.with_tiers(|tier0, _| unsafe { tier0.deallocate_by_owner(group.value()) });
    }

    fn group_bytes(&self, group: GroupId) -> usize {
        self.with_tiers(|tier0, _| tier0.group_bytes(group.value()))
    }
}

unsafe impl<A: KernelMemoryAllocator> GlobalAlloc for MemoryManager<A> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        self.with_tiers(|tier0, policy| policy.allocate(tier0, layout))
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        self.with_tiers(|tier0, policy| policy.deallocate(tier0, ptr, layout));
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        self.with_tiers(|tier0, policy| policy.reallocate(tier0, ptr, layout, new_size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::irq_guard::init_cpu;
    use crate::irq_guard::test_support::{clear_cpu, leak_stub, locked_cpu};
    use crate::memory::block_supplier::BlockSupplier;
    use crate::memory::free_list_allocator::{ALLOC_HDR, BACKREF_BYTES, BLOCK_HDR};
    use crate::memory::slab_heap;
    use crate::memory::{BlockUse, MemoryBlock};
    use core::alloc::{GlobalAlloc, Layout};

    fn make_manager(memory: &mut Vec<u8>) -> MemoryManager {
        make_manager_with(KernelSlabAllocator::new(), memory)
    }

    fn make_manager_with<A: KernelMemoryAllocator>(
        kernel_allocator: A,
        memory: &mut Vec<u8>,
    ) -> MemoryManager<A> {
        let manager = MemoryManager::new(kernel_allocator);
        let blocks = MemoryBlocks {
            blocks: core::array::from_fn(|i| {
                if i == 0 {
                    MemoryBlock::free(memory.as_mut_ptr() as usize, memory.len())
                } else {
                    MemoryBlock::free(0, 0)
                }
            }),
            count: 1,
        };
        manager.bootstrap(&blocks);
        manager
    }

    fn used<A: KernelMemoryAllocator>(manager: &MemoryManager<A>) -> usize {
        let stats = manager.stats();
        stats.total_bytes - stats.free_bytes
    }

    struct PassThrough;

    impl KernelMemoryAllocator for PassThrough {
        fn allocate<S: BlockSupplier>(&mut self, tier0: &mut S, layout: Layout) -> *mut u8 {
            tier0.allocate_block(layout, BlockOwner::Kernel).unwrap_or(core::ptr::null_mut())
        }

        fn deallocate<S: BlockSupplier>(&mut self, tier0: &mut S, pointer: *mut u8, layout: Layout) {
            tier0.free_block(pointer, layout.align());
        }
    }

    #[test]
    fn an_injected_policy_routes_small_blocks_through_tier0() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager_with(PassThrough, &mut memory);
        let layout = Layout::from_size_align(64, 8).unwrap();
        let ptr = unsafe { manager.alloc(layout) };
        assert!(!ptr.is_null());
        assert_eq!(used(&manager), 64 + ALLOC_HDR);
        unsafe { manager.dealloc(ptr, layout) };
        assert_eq!(used(&manager), 0);
    }

    #[test]
    fn used_starts_at_zero() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        assert_eq!(used(&manager), 0);
    }

    #[test]
    fn alloc_returns_non_null() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let layout = Layout::from_size_align(64, 8).unwrap();
        let ptr = unsafe { manager.alloc(layout) };
        assert!(!ptr.is_null());
        unsafe { manager.dealloc(ptr, layout) };
    }

    #[test]
    fn alloc_increases_used() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let layout = Layout::from_size_align(64, 8).unwrap();
        let ptr = unsafe { manager.alloc(layout) };
        let arena_used = used(&manager);
        assert!(arena_used >= slab_heap::ARENA_PAGES * slab_heap::PAGE);
        assert!(arena_used < slab_heap::ARENA_PAGES * slab_heap::PAGE + slab_heap::PAGE);
        unsafe { manager.dealloc(ptr, layout) };
    }

    #[test]
    fn dealloc_of_a_small_kernel_block_retains_the_arena() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let layout = Layout::from_size_align(64, 8).unwrap();
        let ptr = unsafe { manager.alloc(layout) };
        let with_arena = used(&manager);
        unsafe { manager.dealloc(ptr, layout) };
        assert_eq!(used(&manager), with_arena);
    }

    #[test]
    fn an_image_request_returns_a_block() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let layout = Layout::from_size_align(64, 8).unwrap();
        let block = manager
            .allocate_image(layout, GroupId::allocate())
            .expect("allocate an owner block");
        unsafe { manager.free_owned(block, layout) };
    }

    #[test]
    fn a_heap_request_tracks_used() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let layout = Layout::from_size_align(128, 8).unwrap();
        let block = manager
            .allocate_heap(layout, GroupId::allocate())
            .expect("allocate an owner block");
        assert_eq!(used(&manager), 128 + ALLOC_HDR);
        unsafe { manager.free_owned(block, layout) };
        assert_eq!(used(&manager), 0);
    }

    #[test]
    #[should_panic(expected = "a Tier 0 owner block reached the slab")]
    fn a_group_block_freed_through_the_policy_trips_the_routing_guard() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let layout = Layout::from_size_align(64, 8).unwrap();
        let block = manager
            .allocate_image(layout, GroupId::allocate())
            .expect("allocate an owner block");
        unsafe { manager.dealloc(block.as_ptr(), layout) };
    }

    #[test]
    fn a_purpose_request_reports_none_when_the_region_is_exhausted() {
        let mut memory = vec![0u8; 128];
        let manager = make_manager(&mut memory);
        let layout = Layout::from_size_align(256, 8).unwrap();
        assert_eq!(manager.allocate_image(layout, GroupId::allocate()), None);
        assert_eq!(used(&manager), 0);
        let fits = Layout::from_size_align(64, 8).unwrap();
        let block = manager
            .allocate_image(fits, GroupId::allocate())
            .expect("a block that fits is served");
        assert_eq!(used(&manager), 64 + ALLOC_HDR);
        unsafe { manager.free_owned(block, fits) };
        assert_eq!(used(&manager), 0);
    }

    #[test]
    fn overaligned_alloc_returns_aligned_pointer_and_tracks_used() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let layout = Layout::from_size_align(64, 1024).unwrap();
        let ptr = unsafe { manager.alloc(layout) };
        assert!(!ptr.is_null());
        assert_eq!(ptr as usize % 1024, 0);
        let charge = 64 + ALLOC_HDR + BACKREF_BYTES;
        let overaligned_used = used(&manager);
        assert!(overaligned_used >= charge);
        assert!(overaligned_used < charge + BLOCK_HDR);
        unsafe { manager.dealloc(ptr, layout) };
        assert_eq!(used(&manager), 0);
    }

    #[test]
    fn small_overaligned_alloc_is_served_by_a_wider_slab_class() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let layout = Layout::from_size_align(64, 64).unwrap();
        let ptr = unsafe { manager.alloc(layout) };
        assert!(!ptr.is_null());
        assert_eq!(ptr as usize % 64, 0);
        assert!(used(&manager) >= slab_heap::ARENA_PAGES * slab_heap::PAGE);
        unsafe { manager.dealloc(ptr, layout) };
    }

    #[test]
    fn sweep_group_returns_blocks_to_the_free_list() {
        let mut memory = vec![0u8; 4096];
        let manager = make_manager(&mut memory);
        let group = GroupId::allocate();
        let small = Layout::from_size_align(64, 8).unwrap();
        let large = Layout::from_size_align(4000, 8).unwrap();
        let _ = manager.allocate_image(small, group);
        assert!(unsafe { manager.alloc(large) }.is_null());
        unsafe { manager.sweep_group(group) };
        assert!(!unsafe { manager.alloc(large) }.is_null());
    }

    #[test]
    fn sweep_group_tracks_used() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let group = GroupId::allocate();
        let task_layout = Layout::from_size_align(128, 8).unwrap();
        let kernel_layout = Layout::from_size_align(1024, 8).unwrap();
        let _ = manager.allocate_image(task_layout, group);
        let kernel_ptr = unsafe { manager.alloc(kernel_layout) };
        assert_eq!(used(&manager), 128 + 1024 + 2 * ALLOC_HDR);
        unsafe { manager.sweep_group(group) };
        assert_eq!(used(&manager), 1024 + ALLOC_HDR);
        unsafe { manager.dealloc(kernel_ptr, kernel_layout) };
        assert_eq!(used(&manager), 0);
    }

    #[test]
    fn kernel_small_blocks_are_invisible_to_group_accounting_and_sweep() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let group = GroupId::allocate();
        let layout = Layout::from_size_align(64, 8).unwrap();
        let kernel_ptr = unsafe { manager.alloc(layout) };
        let _ = manager.allocate_image(layout, group);
        let with_both = used(&manager);
        assert!(with_both >= slab_heap::ARENA_PAGES * slab_heap::PAGE + 64 + ALLOC_HDR);
        assert_eq!(manager.group_bytes(group), 64 + ALLOC_HDR);
        unsafe { manager.sweep_group(group) };
        let arena_only = used(&manager);
        assert!(arena_only >= slab_heap::ARENA_PAGES * slab_heap::PAGE);
        assert!(arena_only < slab_heap::ARENA_PAGES * slab_heap::PAGE + slab_heap::PAGE);
        unsafe { manager.dealloc(kernel_ptr, layout) };
        assert_eq!(used(&manager), arena_only);
    }

    #[test]
    fn group_release_of_slab_allocation_restores_used_exactly() {
        let mut memory = vec![0u8; 4 * 1024 * 1024];
        let manager = make_manager(&mut memory);
        let group = GroupId::allocate();
        let kernel_layout = Layout::from_size_align(2 * 1024 * 1024, 8).unwrap();
        let kernel_ptr = unsafe { manager.alloc(kernel_layout) };
        assert_eq!(used(&manager), 2 * 1024 * 1024 + ALLOC_HDR);
        let slab_layout = Layout::from_size_align(65_536, 4_096).unwrap();
        let _ = manager.allocate_image(slab_layout, group);
        let slab_charge = 65_536 + ALLOC_HDR + BACKREF_BYTES;
        let with_slab = used(&manager);
        assert!(with_slab >= 2 * 1024 * 1024 + ALLOC_HDR + slab_charge);
        assert!(with_slab < 2 * 1024 * 1024 + ALLOC_HDR + slab_charge + BLOCK_HDR);
        unsafe { manager.sweep_group(group) };
        assert_eq!(used(&manager), 2 * 1024 * 1024 + ALLOC_HDR);
        unsafe { manager.dealloc(kernel_ptr, kernel_layout) };
        assert_eq!(used(&manager), 0);
    }

    #[test]
    fn group_release_of_unaligned_allocation_restores_used_to_zero() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let group = GroupId::allocate();
        let odd = Layout::from_size_align(100, 8).unwrap();
        let _ = manager.allocate_image(odd, group);
        assert_eq!(used(&manager), 104 + ALLOC_HDR);
        unsafe { manager.sweep_group(group) };
        assert_eq!(used(&manager), 0);
    }

    #[test]
    fn release_unknown_task_allocations_changes_nothing() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let group = GroupId::allocate();
        let layout = Layout::from_size_align(64, 8).unwrap();
        let block = manager
            .allocate_image(layout, group)
            .expect("allocate an owner block");
        unsafe { manager.sweep_group(GroupId::allocate()) };
        assert_eq!(used(&manager), 64 + ALLOC_HDR);
        unsafe { manager.free_owned(block, layout) };
        assert_eq!(used(&manager), 0);
    }

    #[test]
    fn stats_of_fresh_manager_reports_the_full_region_as_free() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let stats = manager.stats();
        assert_eq!(used(&manager), 0);
        assert_eq!(stats.total_bytes, 1024 * 1024);
        assert_eq!(stats.free_block_count, 1);
        assert!(stats.free_bytes > 0);
        assert!(stats.free_bytes <= stats.total_bytes);
        assert_eq!(stats.largest_free_block, stats.free_bytes);
    }

    #[test]
    fn stats_follow_allocation_and_release() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let fresh = manager.stats();
        let layout = Layout::from_size_align(128, 8).unwrap();
        let ptr = unsafe { manager.alloc(layout) };
        let after = manager.stats();
        let arena_used = fresh.total_bytes - after.free_bytes;
        assert!(arena_used >= slab_heap::ARENA_PAGES * slab_heap::PAGE);
        assert_eq!(after.total_bytes, fresh.total_bytes);
        assert!(after.largest_free_block < fresh.largest_free_block);
        unsafe { manager.dealloc(ptr, layout) };
        let retained = manager.stats();
        assert_eq!(retained.free_bytes, after.free_bytes);
        assert_eq!(retained.free_block_count, after.free_block_count);
        assert_eq!(retained.largest_free_block, after.largest_free_block);
    }

    #[test]
    fn global_allocator_blocks_are_invisible_to_group_accounting_and_sweep() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let group = GroupId::allocate();
        let image_like = Layout::from_size_align(196 * 1024, 1).unwrap();
        unsafe {
            let image = manager.alloc(image_like);
            assert!(!image.is_null());
            let held = used(&manager);
            assert_eq!(held, 196 * 1024 + ALLOC_HDR);

            assert_eq!(manager.group_bytes(GroupId::allocate()), 0);
            assert_eq!(manager.group_bytes(group), 0);
            manager.sweep_group(group);
            assert_eq!(used(&manager), held, "the group sweep must not touch a Kernel-stamped block");

            manager.dealloc(image, image_like);
            assert_eq!(used(&manager), 0);
        }
    }

    #[test]
    fn align_one_allocations_land_on_the_block_alignment_grid() {
        let block_align = core::mem::align_of::<usize>();
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let mut blocks = Vec::new();
        unsafe {
            for size in [4096usize, 64 * 1024, 196 * 1024] {
                let layout = Layout::from_size_align(size, 1).unwrap();
                let ptr = manager.alloc(layout);
                assert!(!ptr.is_null());
                assert_eq!(
                    ptr as usize % block_align,
                    0,
                    "a Vec<u8> allocation is guaranteed no better than the {block_align}-byte grid"
                );
                blocks.push((layout, ptr));
            }
            for (layout, ptr) in blocks {
                manager.dealloc(ptr, layout);
            }
        }
        assert_eq!(used(&manager), 0);
    }

    #[test]
    fn small_align_one_allocation_lands_on_its_class_grid() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let layout = Layout::from_size_align(64, 1).unwrap();
        let ptr = unsafe { manager.alloc(layout) };
        assert!(!ptr.is_null());
        assert_eq!(ptr as usize % 64, 0);
        assert!(used(&manager) >= slab_heap::ARENA_PAGES * slab_heap::PAGE);
        unsafe { manager.dealloc(ptr, layout) };
    }

    #[test]
    fn realloc_within_a_class_keeps_the_pointer() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let layout = Layout::from_size_align(40, 8).unwrap();
        let ptr = unsafe { manager.alloc(layout) };
        let shrunk = unsafe { manager.realloc(ptr, layout, 36) };
        assert_eq!(shrunk, ptr);
        let grown = unsafe { manager.realloc(ptr, Layout::from_size_align(36, 8).unwrap(), 40) };
        assert_eq!(grown, ptr);
        unsafe { manager.dealloc(grown, Layout::from_size_align(40, 8).unwrap()) };
    }

    #[test]
    fn realloc_across_a_class_moves_the_block_and_keeps_the_content() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let layout = Layout::from_size_align(24, 8).unwrap();
        let ptr = unsafe { manager.alloc(layout) };
        unsafe { core::ptr::write_bytes(ptr, 0xA5, 24) };
        let grown = unsafe { manager.realloc(ptr, layout, 64) };
        assert!(!grown.is_null() && grown != ptr);
        let content = unsafe { core::slice::from_raw_parts(grown, 24) };
        assert!(content.iter().all(|byte| *byte == 0xA5));
        unsafe { manager.dealloc(grown, Layout::from_size_align(64, 8).unwrap()) };
    }

    #[test]
    fn realloc_crosses_the_tier_boundary_in_both_directions() {
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let large = Layout::from_size_align(1024, 8).unwrap();
        let ptr = unsafe { manager.alloc(large) };
        unsafe { core::ptr::write_bytes(ptr, 0x5C, 1024) };
        let small = unsafe { manager.realloc(ptr, large, 64) };
        assert!(!small.is_null());
        let in_slab = unsafe { core::slice::from_raw_parts(small, 64) };
        assert!(in_slab.iter().all(|byte| *byte == 0x5C));
        let small_layout = Layout::from_size_align(64, 8).unwrap();
        let back = unsafe { manager.realloc(small, small_layout, 1024) };
        assert!(!back.is_null());
        let wide = unsafe { core::slice::from_raw_parts(back, 64) };
        assert!(wide.iter().all(|byte| *byte == 0x5C));
        unsafe { manager.dealloc(back, Layout::from_size_align(1024, 8).unwrap()) };
    }

    #[test]
    fn a_held_block_counts_in_total_but_never_in_free() {
        let mut heap = vec![0u8; 1024 * 1024];
        let mut held = vec![0u8; 64 * 1024];
        let heap_base = heap.as_mut_ptr() as usize;
        let held_base = held.as_mut_ptr() as usize;
        let manager = MemoryManager::new(KernelSlabAllocator::new());
        let blocks = MemoryBlocks {
            blocks: core::array::from_fn(|i| match i {
                0 => MemoryBlock::free(heap_base, heap.len()),
                1 => MemoryBlock {
                    start: held_base,
                    size: held.len(),
                    use_: BlockUse::Held,
                },
                _ => MemoryBlock::free(0, 0),
            }),
            count: 2,
        };
        manager.bootstrap(&blocks);
        let stats = manager.stats();
        assert_eq!(stats.total_bytes, heap.len() + held.len());
        let used_now = used(&manager);
        assert!(
            used_now >= held.len() && used_now < held.len() + BLOCK_HDR,
            "the held block reads as used (it is counted in total but never free): used {used_now}"
        );
    }

    #[test]
    fn release_held_returns_the_held_region_to_the_heap_once() {
        let mut heap = vec![0u8; 1024 * 1024];
        let mut held = vec![0u8; 64 * 1024];
        let heap_base = heap.as_mut_ptr() as usize;
        let held_base = held.as_mut_ptr() as usize;
        let manager = MemoryManager::new(KernelSlabAllocator::new());
        let blocks = MemoryBlocks {
            blocks: core::array::from_fn(|i| match i {
                0 => MemoryBlock::free(heap_base, heap.len()),
                1 => MemoryBlock {
                    start: held_base,
                    size: held.len(),
                    use_: BlockUse::Held,
                },
                _ => MemoryBlock::free(0, 0),
            }),
            count: 2,
        };
        manager.bootstrap(&blocks);
        let before = manager.stats();
        assert_eq!(manager.release_held(), held.len());
        let after = manager.stats();
        assert_eq!(after.total_bytes, before.total_bytes);
        assert_eq!(after.free_bytes, before.free_bytes + held.len());
        assert_eq!(manager.release_held(), 0, "nothing stays held after the release");
        assert_eq!(manager.stats(), after);
    }

    fn masks_once_around(name: &str, manager: &MemoryManager, op: impl FnOnce(&MemoryManager)) {
        let _lock = locked_cpu();
        let cpu = leak_stub(true);
        init_cpu(cpu);
        op(manager);
        assert_eq!(cpu.disables.load(Ordering::Relaxed), 1, "{name}: the window disables interrupts once");
        assert_eq!(cpu.enables.load(Ordering::Relaxed), 1, "{name}: the window re-enables interrupts once");
        assert!(cpu.enabled.load(Ordering::Relaxed), "{name}: interrupts are restored");
    }

    fn stays_masked_when_entered_masked(name: &str, manager: &MemoryManager, op: impl FnOnce(&MemoryManager)) {
        let _lock = locked_cpu();
        let cpu = leak_stub(false);
        init_cpu(cpu);
        op(manager);
        assert_eq!(cpu.enables.load(Ordering::Relaxed), 0, "{name}: a masked entry never enables interrupts");
        assert!(!cpu.enabled.load(Ordering::Relaxed), "{name}: interrupts stay off");
    }

    fn alloc_block(manager: &MemoryManager, layout: Layout) -> *mut u8 {
        let ptr = unsafe { manager.alloc(layout) };
        assert!(!ptr.is_null(), "the setup allocation returns a block");
        ptr
    }

    #[test]
    fn allocator_windows_mask_once_and_restore_when_interrupts_were_on() {
        let layout = Layout::from_size_align(64, 8).unwrap();

        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        masks_once_around("allocate", &manager, |m| {
            assert!(m.allocate_image(layout, GroupId::allocate()).is_some());
        });

        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let group = GroupId::allocate();
        masks_once_around("group_bytes", &manager, |m| {
            assert_eq!(m.group_bytes(group), 0);
        });

        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        masks_once_around("release_held", &manager, |m| {
            assert_eq!(m.release_held(), 0);
        });

        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        masks_once_around("stats", &manager, |m| {
            assert!(m.stats().total_bytes > 0);
        });
    }

    #[test]
    fn allocator_windows_keep_interrupts_off_when_entered_masked() {
        let layout = Layout::from_size_align(64, 8).unwrap();

        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        stays_masked_when_entered_masked("allocate", &manager, |m| {
            assert!(m.allocate_image(layout, GroupId::allocate()).is_some());
        });

        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let group = GroupId::allocate();
        stays_masked_when_entered_masked("group_bytes", &manager, |m| {
            assert_eq!(m.group_bytes(group), 0);
        });

        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        stays_masked_when_entered_masked("release_held", &manager, |m| {
            assert_eq!(m.release_held(), 0);
        });

        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        stays_masked_when_entered_masked("stats", &manager, |m| {
            assert!(m.stats().total_bytes > 0);
        });
    }

    #[test]
    fn global_alloc_entry_points_mask_once_and_restore_when_interrupts_were_on() {
        let layout = Layout::from_size_align(64, 8).unwrap();

        clear_cpu();
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        masks_once_around("alloc", &manager, |m| {
            let ptr = unsafe { m.alloc(layout) };
            assert!(!ptr.is_null(), "alloc returns a block");
        });

        clear_cpu();
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let ptr = alloc_block(&manager, layout);
        masks_once_around("dealloc", &manager, |m| {
            unsafe { m.dealloc(ptr, layout) };
        });

        clear_cpu();
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let ptr = alloc_block(&manager, layout);
        masks_once_around("realloc", &manager, |m| {
            let moved = unsafe { m.realloc(ptr, layout, 128) };
            assert!(!moved.is_null(), "realloc returns a block");
        });

        clear_cpu();
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let owned = manager.allocate_image(layout, GroupId::allocate()).unwrap();
        masks_once_around("free_owned", &manager, |m| {
            unsafe { m.free_owned(owned, layout) };
        });

        clear_cpu();
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let group = GroupId::allocate();
        assert!(manager.allocate_image(layout, group).is_some());
        masks_once_around("sweep_group", &manager, |m| {
            unsafe { m.sweep_group(group) };
        });
    }

    #[test]
    fn global_alloc_entry_points_keep_interrupts_off_when_entered_masked() {
        let layout = Layout::from_size_align(64, 8).unwrap();

        clear_cpu();
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        stays_masked_when_entered_masked("alloc", &manager, |m| {
            let ptr = unsafe { m.alloc(layout) };
            assert!(!ptr.is_null(), "alloc returns a block");
        });

        clear_cpu();
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let ptr = alloc_block(&manager, layout);
        stays_masked_when_entered_masked("dealloc", &manager, |m| {
            unsafe { m.dealloc(ptr, layout) };
        });

        clear_cpu();
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let ptr = alloc_block(&manager, layout);
        stays_masked_when_entered_masked("realloc", &manager, |m| {
            let moved = unsafe { m.realloc(ptr, layout, 128) };
            assert!(!moved.is_null(), "realloc returns a block");
        });

        clear_cpu();
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let owned = manager.allocate_image(layout, GroupId::allocate()).unwrap();
        stays_masked_when_entered_masked("free_owned", &manager, |m| {
            unsafe { m.free_owned(owned, layout) };
        });

        clear_cpu();
        let mut memory = vec![0u8; 1024 * 1024];
        let manager = make_manager(&mut memory);
        let group = GroupId::allocate();
        assert!(manager.allocate_image(layout, group).is_some());
        stays_masked_when_entered_masked("sweep_group", &manager, |m| {
            unsafe { m.sweep_group(group) };
        });
    }
}
