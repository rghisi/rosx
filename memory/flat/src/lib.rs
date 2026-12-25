#![cfg_attr(not(test), no_std)]

use core::alloc::Layout;
use core::ptr::NonNull;

use kernel::platform::memory::{BlockStore, BlockTag, MemoryModel};
use kernel::task::GroupId;

pub struct FlatMemory {
    store: &'static dyn BlockStore,
}

impl MemoryModel for FlatMemory {
    fn new(store: &'static dyn BlockStore) -> Self {
        FlatMemory { store }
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
    use std::sync::Mutex;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Call {
        Allocate(Layout, BlockTag),
        Free(usize, Layout),
        Sweep(GroupId),
        GroupBytes(GroupId),
    }

    struct FakeStore {
        calls: Mutex<Vec<Call>>,
        answer: Option<usize>,
        bytes: usize,
    }

    impl FakeStore {
        fn new() -> Self {
            FakeStore {
                calls: Mutex::new(Vec::new()),
                answer: None,
                bytes: 0,
            }
        }

        fn with_answer(answer: usize, bytes: usize) -> Self {
            FakeStore {
                calls: Mutex::new(Vec::new()),
                answer: Some(answer),
                bytes,
            }
        }

        fn calls(&self) -> Vec<Call> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl BlockStore for FakeStore {
        fn allocate(&self, layout: Layout, tag: BlockTag) -> Option<NonNull<u8>> {
            self.calls.lock().unwrap().push(Call::Allocate(layout, tag));
            self.answer.and_then(|address| NonNull::new(address as *mut u8))
        }

        unsafe fn free(&self, block: NonNull<u8>, layout: Layout) {
            self.calls.lock().unwrap().push(Call::Free(block.as_ptr() as usize, layout));
        }

        unsafe fn sweep(&self, group: GroupId) {
            self.calls.lock().unwrap().push(Call::Sweep(group));
        }

        fn group_bytes(&self, group: GroupId) -> usize {
            self.calls.lock().unwrap().push(Call::GroupBytes(group));
            self.bytes
        }
    }

    fn layout(size: usize) -> Layout {
        Layout::from_size_align(size, 8).unwrap()
    }

    fn block() -> usize {
        static CELL: u8 = 0;
        &CELL as *const u8 as *mut u8 as usize
    }

    #[test]
    fn the_three_requests_stamp_the_tag_the_purpose_names() {
        let store: &'static FakeStore = Box::leak(Box::new(FakeStore::with_answer(block(), 0)));
        let model = FlatMemory::new(store);
        let group = GroupId::from_value(7);
        assert!(model.allocate_image(layout(64), group).is_some());
        assert!(model.allocate_stack(layout(128), group).is_some());
        assert!(model.allocate_heap(layout(256), group).is_some());
        assert_eq!(
            store.calls(),
            vec![
                Call::Allocate(layout(64), BlockTag::Group(group)),
                Call::Allocate(layout(128), BlockTag::Stack(group)),
                Call::Allocate(layout(256), BlockTag::Group(group)),
            ]
        );
    }

    #[test]
    fn a_store_that_answers_nothing_propagates_none() {
        let store: &'static FakeStore = Box::leak(Box::new(FakeStore::new()));
        let model = FlatMemory::new(store);
        assert!(model.allocate_image(layout(64), GroupId::from_value(1)).is_none());
    }

    #[test]
    fn release_destroy_and_group_bytes_forward_unchanged() {
        let store: &'static FakeStore = Box::leak(Box::new(FakeStore::new()));
        let model = FlatMemory::new(store);
        let group = GroupId::from_value(3);
        unsafe { model.release(NonNull::new(block() as *mut u8).unwrap(), layout(64)) };
        unsafe { model.destroy(group) };
        assert_eq!(model.group_bytes(group), 0);
        assert_eq!(
            store.calls(),
            vec![
                Call::Free(block(), layout(64)),
                Call::Sweep(group),
                Call::GroupBytes(group),
            ]
        );
    }
}
