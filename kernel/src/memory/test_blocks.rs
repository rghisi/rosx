use std::alloc::{alloc, dealloc, Layout};
use std::sync::Mutex;

use crate::memory::free_list_allocator::BlockOwner;
use crate::ports::driven::ForGroupMemory;
use crate::task::GroupId;
use core::ptr::NonNull;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum Purpose {
    Image,
    Stack,
    Heap,
}

struct LiveBlock {
    pointer: usize,
    layout: Layout,
    owner: BlockOwner,
    purpose: Purpose,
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

    pub(crate) fn purposes(&self, group: GroupId) -> Vec<Purpose> {
        self.live
            .lock()
            .unwrap()
            .iter()
            .filter(|block| match block.owner {
                BlockOwner::Group(id) | BlockOwner::Stack(id) => id == group.value(),
                BlockOwner::Kernel => false,
            })
            .map(|block| block.purpose)
            .collect()
    }

    fn allocate_with(&self, layout: Layout, owner: BlockOwner, purpose: Purpose) -> Option<NonNull<u8>> {
        let pointer = NonNull::new(unsafe { alloc(layout) })?;
        self.live.lock().unwrap().push(LiveBlock {
            pointer: pointer.as_ptr() as usize,
            layout,
            owner,
            purpose,
        });
        Some(pointer)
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
    fn allocate_image(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>> {
        self.allocate_with(layout, BlockOwner::Group(group.value()), Purpose::Image)
    }

    fn allocate_stack(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>> {
        self.allocate_with(layout, BlockOwner::Stack(group.value()), Purpose::Stack)
    }

    fn allocate_heap(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>> {
        self.allocate_with(layout, BlockOwner::Group(group.value()), Purpose::Heap)
    }

    /// Safety: the block came from `allocate_image`, `allocate_stack` or
    /// `allocate_heap` with exactly this layout and is live.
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
            .allocate_heap(layout(256), group)
            .expect("the host allocator serves the fake");
        assert_eq!(blocks.live_blocks(), 1);
        assert_eq!(blocks.bytes_for(BlockOwner::Group(group.value())), 256);
        assert_eq!(blocks.purposes(group), vec![Purpose::Heap]);
        unsafe { blocks.free_owned(block, layout(256)) };
        assert_eq!(blocks.live_blocks(), 0);
        assert_eq!(blocks.bytes_for(BlockOwner::Group(group.value())), 0);
    }

    #[test]
    fn the_two_group_purposes_share_the_stamp_but_not_the_record() {
        let blocks = CountingBlocks::new();
        let group = GroupId::allocate();
        let _image = blocks.allocate_image(layout(512), group);
        let _heap = blocks.allocate_heap(layout(256), group);
        assert_eq!(blocks.bytes_for(BlockOwner::Group(group.value())), 512 + 256);
        assert_eq!(blocks.purposes(group), vec![Purpose::Image, Purpose::Heap]);
    }

    #[test]
    fn sweep_frees_the_groups_image_and_heap_blocks_and_spares_its_stack() {
        let blocks = CountingBlocks::new();
        let group = GroupId::allocate();
        let other = GroupId::allocate();
        let _image = blocks.allocate_image(layout(512), group);
        let _heap = blocks.allocate_heap(layout(256), group);
        let _stack = blocks.allocate_stack(layout(1024), group);
        let _foreign = blocks.allocate_image(layout(64), other);

        unsafe { blocks.sweep_group(group) };

        assert_eq!(blocks.live_blocks(), 2);
        assert_eq!(blocks.bytes_for(BlockOwner::Group(group.value())), 0);
        assert_eq!(blocks.bytes_for(BlockOwner::Stack(group.value())), 1024);
        assert_eq!(blocks.bytes_for(BlockOwner::Group(other.value())), 64);
        assert_eq!(blocks.purposes(group), vec![Purpose::Stack]);
    }

    #[test]
    fn group_bytes_sums_the_groups_image_and_stack_blocks() {
        let blocks = CountingBlocks::new();
        let group = GroupId::allocate();
        let _image = blocks.allocate_image(layout(512), group);
        let _stack = blocks.allocate_stack(layout(1024), group);
        assert_eq!(blocks.group_bytes(group), 512 + 1024);

        unsafe { blocks.sweep_group(group) };
        assert_eq!(
            blocks.group_bytes(group),
            1024,
            "the stack stays accounted after the sweep, exactly as in Tier 0"
        );
    }
}
