use std::alloc::{alloc, dealloc, Layout};
use std::sync::Mutex;

use crate::memory::free_list_allocator::BlockOwner;
use crate::ports::driven::ForGroupMemory;
use crate::task::GroupId;
use core::ptr::NonNull;

struct LiveBlock {
    pointer: usize,
    layout: Layout,
    owner: BlockOwner,
}

pub(crate) struct CountingBlocks {
    live: Mutex<Vec<LiveBlock>>,
}

impl CountingBlocks {
    pub(crate) fn new() -> Self {
        CountingBlocks {
            live: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn live_blocks(&self) -> usize {
        self.live.lock().unwrap().len()
    }

    pub(crate) fn bytes_for(&self, owner: BlockOwner) -> usize {
        self.live
            .lock()
            .unwrap()
            .iter()
            .filter(|block| block.owner == owner)
            .map(|block| block.layout.size())
            .sum()
    }

    fn take_live(&self, pointer: usize) -> LiveBlock {
        let mut live = self.live.lock().unwrap();
        let index = live
            .iter()
            .position(|block| block.pointer == pointer)
            .expect("a block this fake never handed out");
        live.remove(index)
    }
}

impl ForGroupMemory for CountingBlocks {
    fn allocate(&self, layout: Layout, owner: BlockOwner) -> Option<NonNull<u8>> {
        let pointer = NonNull::new(unsafe { alloc(layout) })?;
        self.live.lock().unwrap().push(LiveBlock {
            pointer: pointer.as_ptr() as usize,
            layout,
            owner,
        });
        Some(pointer)
    }

    /// Safety: the block came from `allocate` with exactly this layout and is live.
    /// See docs/rationale/kernel-slab-heap.md.
    unsafe fn free_owned(&self, block: NonNull<u8>, layout: Layout) {
        let held = self.take_live(block.as_ptr() as usize);
        assert_eq!(
            held.layout, layout,
            "free_owned must carry back the layout allocate handed out"
        );
        unsafe { dealloc(held.pointer as *mut u8, layout) };
    }

    /// Safety: the group has no live member and no borrow into its blocks survives.
    /// See docs/rationale/group-stamped-program-memory.md.
    unsafe fn sweep_group(&self, group: GroupId) {
        let doomed: Vec<LiveBlock> = {
            let mut live = self.live.lock().unwrap();
            let mut index = 0;
            let mut freed = Vec::new();
            while index < live.len() {
                if live[index].owner == BlockOwner::Group(group.value()) {
                    freed.push(live.remove(index));
                } else {
                    index += 1;
                }
            }
            freed
        };
        for block in doomed {
            unsafe { dealloc(block.pointer as *mut u8, block.layout) };
        }
    }

    fn group_bytes(&self, group: GroupId) -> usize {
        self.live
            .lock()
            .unwrap()
            .iter()
            .filter(|block| match block.owner {
                BlockOwner::Group(id) | BlockOwner::Stack(id) => id == group.value(),
                BlockOwner::Kernel => false,
            })
            .map(|block| block.layout.size())
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(size: usize) -> Layout {
        Layout::from_size_align(size, 8).unwrap()
    }

    #[test]
    fn allocate_and_free_adjust_the_counters() {
        let blocks = CountingBlocks::new();
        let group = GroupId::allocate();
        assert_eq!(blocks.live_blocks(), 0);
        let block = blocks
            .allocate(layout(256), BlockOwner::Group(group.value()))
            .expect("the host allocator serves the fake");
        assert_eq!(blocks.live_blocks(), 1);
        assert_eq!(blocks.bytes_for(BlockOwner::Group(group.value())), 256);
        unsafe { blocks.free_owned(block, layout(256)) };
        assert_eq!(blocks.live_blocks(), 0);
        assert_eq!(blocks.bytes_for(BlockOwner::Group(group.value())), 0);
    }

    #[test]
    fn sweep_frees_only_the_groups_heap_blocks() {
        let blocks = CountingBlocks::new();
        let group = GroupId::allocate();
        let other = GroupId::allocate();
        let _heap = blocks.allocate(layout(512), BlockOwner::Group(group.value()));
        let _stack = blocks.allocate(layout(1024), BlockOwner::Stack(group.value()));
        let _foreign = blocks.allocate(layout(64), BlockOwner::Group(other.value()));

        unsafe { blocks.sweep_group(group) };

        assert_eq!(blocks.live_blocks(), 2);
        assert_eq!(blocks.bytes_for(BlockOwner::Group(group.value())), 0);
        assert_eq!(blocks.bytes_for(BlockOwner::Stack(group.value())), 1024);
        assert_eq!(blocks.bytes_for(BlockOwner::Group(other.value())), 64);
    }

    #[test]
    fn group_bytes_sums_the_groups_heap_and_stack_blocks() {
        let blocks = CountingBlocks::new();
        let group = GroupId::allocate();
        let _heap = blocks.allocate(layout(512), BlockOwner::Group(group.value()));
        let _stack = blocks.allocate(layout(1024), BlockOwner::Stack(group.value()));
        assert_eq!(blocks.group_bytes(group), 512 + 1024);

        unsafe { blocks.sweep_group(group) };
        assert_eq!(
            blocks.group_bytes(group),
            1024,
            "the stack stays accounted after the sweep, exactly as in Tier 0"
        );
    }

    #[test]
    fn kernel_blocks_are_invisible_to_the_group_ledger() {
        let blocks = CountingBlocks::new();
        let group = GroupId::allocate();
        let _kernel = blocks.allocate(layout(128), BlockOwner::Kernel);
        assert_eq!(blocks.group_bytes(group), 0);
        unsafe { blocks.sweep_group(group) };
        assert_eq!(blocks.live_blocks(), 1);
    }
}
