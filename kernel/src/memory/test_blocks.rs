use std::alloc::{alloc, dealloc, Layout};
use std::sync::Mutex;

use crate::memory::free_list_allocator::BlockOwner;
use crate::platform::memory::{BlockStore, BlockTag, MemoryModel};
use crate::task::GroupId;
use core::ptr::NonNull;

struct LiveBlock {
    pointer: usize,
    layout: Layout,
    tag: BlockTag,
}

pub(crate) struct CountingBlocks {
    live: Mutex<Vec<LiveBlock>>,
}

fn owner_of(tag: BlockTag) -> BlockOwner {
    match tag {
        BlockTag::Group(group) => BlockOwner::Group(group.value()),
        BlockTag::Stack(group) => BlockOwner::Stack(group.value()),
    }
}

fn group_of(tag: BlockTag) -> GroupId {
    match tag {
        BlockTag::Group(group) | BlockTag::Stack(group) => group,
    }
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
            .filter(|block| owner_of(block.tag) == owner)
            .map(|block| block.layout.size())
            .sum()
    }

    pub(crate) fn tags(&self, group: GroupId) -> Vec<BlockTag> {
        self.live
            .lock()
            .unwrap()
            .iter()
            .filter(|block| group_of(block.tag) == group)
            .map(|block| block.tag)
            .collect()
    }

    fn allocate_tagged(&self, layout: Layout, tag: BlockTag) -> Option<NonNull<u8>> {
        let pointer = NonNull::new(unsafe { alloc(layout) })?;
        self.live.lock().unwrap().push(LiveBlock {
            pointer: pointer.as_ptr() as usize,
            layout,
            tag,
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

impl BlockStore for CountingBlocks {
    fn allocate(&self, layout: Layout, tag: BlockTag) -> Option<NonNull<u8>> {
        self.allocate_tagged(layout, tag)
    }

    /// Safety: the block came from `allocate` with exactly this layout and is live.
    /// See docs/rationale/kernel-slab-heap.md.
    unsafe fn free(&self, block: NonNull<u8>, layout: Layout) {
        let held = self.take_live(block.as_ptr() as usize);
        assert_eq!(held.layout, layout, "free must carry back the layout allocate handed out");
        unsafe { dealloc(held.pointer as *mut u8, layout) };
    }

    /// Safety: the group has no live member and no borrow into its blocks survives.
    /// See docs/rationale/group-stamped-program-memory.md.
    unsafe fn sweep(&self, group: GroupId) {
        let doomed: Vec<LiveBlock> = {
            let mut live = self.live.lock().unwrap();
            let mut index = 0;
            let mut freed = Vec::new();
            while index < live.len() {
                if live[index].tag == BlockTag::Group(group) {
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
            .filter(|block| group_of(block.tag) == group)
            .map(|block| block.layout.size())
            .sum()
    }
}

pub(crate) struct TestMemoryModel {
    store: &'static dyn BlockStore,
}

impl MemoryModel for TestMemoryModel {
    fn new(store: &'static dyn BlockStore) -> Self {
        TestMemoryModel { store }
    }

    fn allocate_image(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>> {
        self.store.allocate(layout, BlockTag::Group(group))
    }

    fn allocate_stack(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>> {
        self.store.allocate(layout, BlockTag::Stack(group))
    }

    fn allocate_heap(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>> {
        self.store.allocate(layout, BlockTag::Group(group))
    }

    /// Safety: the block came from this model with exactly this layout and is live.
    /// See docs/rationale/kernel-slab-heap.md.
    unsafe fn release(&self, block: NonNull<u8>, layout: Layout) {
        unsafe { self.store.free(block, layout) };
    }

    /// Safety: the group has no live member and no borrow into its blocks survives.
    /// See docs/rationale/group-stamped-program-memory.md.
    unsafe fn destroy(&self, group: GroupId) {
        unsafe { self.store.sweep(group) };
    }

    fn group_bytes(&self, group: GroupId) -> usize {
        self.store.group_bytes(group)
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
            .allocate(layout(256), BlockTag::Group(group))
            .expect("the host allocator serves the fake");
        assert_eq!(blocks.live_blocks(), 1);
        assert_eq!(blocks.bytes_for(BlockOwner::Group(group.value())), 256);
        assert_eq!(blocks.tags(group), vec![BlockTag::Group(group)]);
        unsafe { blocks.free(block, layout(256)) };
        assert_eq!(blocks.live_blocks(), 0);
        assert_eq!(blocks.bytes_for(BlockOwner::Group(group.value())), 0);
    }

    #[test]
    fn two_group_tagged_blocks_share_the_stamp_and_the_record() {
        let blocks = CountingBlocks::new();
        let group = GroupId::allocate();
        let _image = blocks.allocate(layout(512), BlockTag::Group(group));
        let _heap = blocks.allocate(layout(256), BlockTag::Group(group));
        assert_eq!(blocks.bytes_for(BlockOwner::Group(group.value())), 512 + 256);
        assert_eq!(blocks.tags(group), vec![BlockTag::Group(group), BlockTag::Group(group)]);
    }

    #[test]
    fn sweep_frees_the_groups_tagged_blocks_and_spares_its_stack() {
        let blocks = CountingBlocks::new();
        let group = GroupId::allocate();
        let other = GroupId::allocate();
        let _block = blocks.allocate(layout(512), BlockTag::Group(group));
        let _heap = blocks.allocate(layout(256), BlockTag::Group(group));
        let _stack = blocks.allocate(layout(1024), BlockTag::Stack(group));
        let _foreign = blocks.allocate(layout(64), BlockTag::Group(other));

        unsafe { blocks.sweep(group) };

        assert_eq!(blocks.live_blocks(), 2);
        assert_eq!(blocks.bytes_for(BlockOwner::Group(group.value())), 0);
        assert_eq!(blocks.bytes_for(BlockOwner::Stack(group.value())), 1024);
        assert_eq!(blocks.bytes_for(BlockOwner::Group(other.value())), 64);
        assert_eq!(blocks.tags(group), vec![BlockTag::Stack(group)]);
    }

    #[test]
    fn group_bytes_sums_the_groups_image_and_stack_blocks() {
        let blocks = CountingBlocks::new();
        let group = GroupId::allocate();
        let _image = blocks.allocate(layout(512), BlockTag::Group(group));
        let _stack = blocks.allocate(layout(1024), BlockTag::Stack(group));
        assert_eq!(blocks.group_bytes(group), 512 + 1024);

        unsafe { blocks.sweep(group) };
        assert_eq!(
            blocks.group_bytes(group),
            1024,
            "the stack stays accounted after the sweep, exactly as in Tier 0"
        );
    }
}
