#![cfg_attr(not(test), no_std)]

use core::alloc::Layout;
use core::ptr::NonNull;

use kernel::platform::memory::{BlockStore, BlockTag, MemoryModel};
use kernel::task::GroupId;

pub const PAGE_SIZE: usize = 4096;

pub trait PageGuard: Send + Sync {
    fn unmap(&self, page: usize) -> bool;
    fn map(&self, page: usize) -> bool;
    fn is_mapped(&self, page: usize) -> bool;
}

pub struct GuardedMemory<P: PageGuard + Default> {
    store: &'static dyn BlockStore,
    pages: P,
}

fn guarded_layout(layout: Layout) -> Option<Layout> {
    if layout.align() > PAGE_SIZE {
        return None;
    }
    Layout::from_size_align(layout.size().checked_add(PAGE_SIZE)?, PAGE_SIZE).ok()
}

fn release_refused(reason: &str, address: usize) {
    #[cfg(not(test))]
    kernel::kprintln!("[MMU] guarded release refused: {reason} addr={address:#x}");
    #[cfg(test)]
    let _ = (reason, address);
}

impl<P: PageGuard + Default> MemoryModel for GuardedMemory<P> {
    fn new(store: &'static dyn BlockStore) -> Self {
        GuardedMemory {
            store,
            pages: P::default(),
        }
    }

    fn allocate_image(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>> {
        self.store.allocate(layout, BlockTag::Group(group))
    }

    /// See docs/rationale/guarded-stack-memory.md.
    fn allocate_stack(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>> {
        let larger = guarded_layout(layout)?;
        let block = self.store.allocate(larger, BlockTag::Stack(group))?;
        let address = block.as_ptr() as usize;
        let Some(stack_address) = address.checked_add(PAGE_SIZE) else {
            unsafe { self.store.free(block, larger) };
            return None;
        };
        if address & (larger.align() - 1) != 0 || !self.pages.unmap(address) {
            unsafe { self.store.free(block, larger) };
            return None;
        }
        NonNull::new(stack_address as *mut u8)
    }

    fn allocate_heap(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>> {
        self.store.allocate(layout, BlockTag::Group(group))
    }

    /// Safety: the block came from this model with exactly this layout and is live.
    /// See docs/rationale/kernel-slab-heap.md.
    unsafe fn release(&self, block: NonNull<u8>, layout: Layout) {
        unsafe { self.store.free(block, layout) };
    }

    /// Safety: the stack came from this model with exactly this layout and is live.
    /// See docs/rationale/guarded-stack-memory.md.
    unsafe fn release_stack(&self, block: NonNull<u8>, layout: Layout) {
        let address = block.as_ptr() as usize;
        let Some(larger) = guarded_layout(layout) else {
            release_refused("layout overflow", address);
            return;
        };
        let Some(guard) = address.checked_sub(PAGE_SIZE) else {
            release_refused("missing guard", address);
            return;
        };
        if guard == 0 || address & (larger.align() - 1) != 0 {
            release_refused("invalid guard layout", address);
            return;
        }
        let guard_mapped = self.pages.is_mapped(guard);
        debug_assert!(
            !guard_mapped,
            "release_stack called for a block without an unmapped guard"
        );
        if guard_mapped {
            release_refused("guard already mapped", address);
            return;
        }
        let Some(original) = NonNull::new(guard as *mut u8) else {
            release_refused("null guard", address);
            return;
        };
        if !self.pages.map(guard) {
            release_refused("cannot restore guard", address);
            return;
        }
        unsafe { self.store.free(original, larger) };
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
        Unmap(usize),
        Map(usize),
        IsMapped(usize),
    }

    struct FakeStore {
        calls: Mutex<Vec<Call>>,
        answer: Option<usize>,
    }

    impl FakeStore {
        fn new(answer: Option<usize>) -> Self {
            FakeStore {
                calls: Mutex::new(Vec::new()),
                answer,
            }
        }

        fn calls(&self) -> Vec<Call> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl BlockStore for FakeStore {
        fn allocate(&self, layout: Layout, tag: BlockTag) -> Option<NonNull<u8>> {
            self.calls.lock().unwrap().push(Call::Allocate(layout, tag));
            self.answer
                .and_then(|address| NonNull::new(address as *mut u8))
        }

        /// See docs/rationale/guarded-stack-memory.md.
        unsafe fn free(&self, block: NonNull<u8>, layout: Layout) {
            self.calls
                .lock()
                .unwrap()
                .push(Call::Free(block.as_ptr() as usize, layout));
        }

        /// See docs/rationale/group-stamped-program-memory.md.
        unsafe fn sweep(&self, _group: GroupId) {}

        fn group_bytes(&self, _group: GroupId) -> usize {
            0
        }
    }

    struct FakeState {
        calls: Vec<Call>,
        mapped: bool,
        unmap_result: bool,
        map_result: bool,
    }

    struct FakePages {
        state: Mutex<FakeState>,
    }

    impl FakePages {
        fn new() -> Self {
            FakePages {
                state: Mutex::new(FakeState {
                    calls: Vec::new(),
                    mapped: true,
                    unmap_result: true,
                    map_result: true,
                }),
            }
        }

        fn calls(&self) -> Vec<Call> {
            self.state.lock().unwrap().calls.clone()
        }
    }

    impl Default for FakePages {
        fn default() -> Self {
            Self::new()
        }
    }

    impl PageGuard for FakePages {
        fn unmap(&self, page: usize) -> bool {
            let mut state = self.state.lock().unwrap();
            state.calls.push(Call::Unmap(page));
            let result = state.unmap_result;
            if result {
                state.mapped = false;
            }
            result
        }

        fn map(&self, page: usize) -> bool {
            let mut state = self.state.lock().unwrap();
            state.calls.push(Call::Map(page));
            let result = state.map_result;
            if result {
                state.mapped = true;
            }
            result
        }

        fn is_mapped(&self, page: usize) -> bool {
            let mut state = self.state.lock().unwrap();
            state.calls.push(Call::IsMapped(page));
            state.mapped
        }
    }

    fn layout(size: usize) -> Layout {
        Layout::from_size_align(size, 8).unwrap()
    }

    fn larger_layout() -> Layout {
        Layout::from_size_align(69_632, PAGE_SIZE).unwrap()
    }

    fn store(address: Option<usize>) -> &'static FakeStore {
        Box::leak(Box::new(FakeStore::new(address)))
    }

    fn model(store: &'static FakeStore) -> GuardedMemory<FakePages> {
        GuardedMemory {
            store,
            pages: FakePages::new(),
        }
    }

    #[test]
    fn stack_allocation_reserves_and_hides_one_page() {
        let store = store(Some(0x20_0000));
        let model = model(store);
        let group = GroupId::from_value(7);
        let stack = model.allocate_stack(layout(65_536), group).unwrap();
        assert_eq!(stack.as_ptr() as usize, 0x20_1000);
        assert_eq!(
            store.calls(),
            vec![Call::Allocate(larger_layout(), BlockTag::Stack(group))]
        );
        assert_eq!(model.pages.calls(), vec![Call::Unmap(0x20_0000)]);
    }

    #[test]
    fn stack_release_restores_the_guard_and_frees_the_larger_block() {
        let store = store(Some(0x20_0000));
        let model = model(store);
        let group = GroupId::from_value(7);
        let stack = model.allocate_stack(layout(65_536), group).unwrap();
        unsafe { model.release_stack(stack, layout(65_536)) };
        assert_eq!(
            store.calls(),
            vec![
                Call::Allocate(larger_layout(), BlockTag::Stack(group)),
                Call::Free(0x20_0000, larger_layout()),
            ]
        );
        assert_eq!(
            model.pages.calls(),
            vec![
                Call::Unmap(0x20_0000),
                Call::IsMapped(0x20_0000),
                Call::Map(0x20_0000),
            ]
        );
    }

    #[test]
    fn image_and_heap_allocations_keep_the_original_layout() {
        let store = store(Some(0x20_0000));
        let model = model(store);
        let group = GroupId::from_value(7);
        model.allocate_image(layout(64), group).unwrap();
        model.allocate_heap(layout(128), group).unwrap();
        assert_eq!(
            store.calls(),
            vec![
                Call::Allocate(layout(64), BlockTag::Group(group)),
                Call::Allocate(layout(128), BlockTag::Group(group)),
            ]
        );
        assert!(model.pages.calls().is_empty());
    }

    #[test]
    fn an_ordinary_release_forwards_the_original_block() {
        let store = store(Some(0x20_0000));
        let model = model(store);
        model.pages.state.lock().unwrap().mapped = false;
        let block = NonNull::new(0x20_1000 as *mut u8).unwrap();
        unsafe { model.release(block, layout(64)) };
        assert_eq!(store.calls(), vec![Call::Free(0x20_1000, layout(64))]);
        assert!(model.pages.calls().is_empty());
    }

    #[test]
    fn a_failed_guard_unmap_returns_the_larger_allocation() {
        struct RefusingPages;

        impl Default for RefusingPages {
            fn default() -> Self {
                RefusingPages
            }
        }

        impl PageGuard for RefusingPages {
            fn unmap(&self, _page: usize) -> bool {
                false
            }
            fn map(&self, _page: usize) -> bool {
                false
            }
            fn is_mapped(&self, _page: usize) -> bool {
                true
            }
        }

        let store = store(Some(0x20_0000));
        let model = GuardedMemory::<RefusingPages>::new(store);
        assert!(
            model
                .allocate_stack(layout(65_536), GroupId::from_value(7))
                .is_none()
        );
        assert_eq!(
            store.calls(),
            vec![
                Call::Allocate(larger_layout(), BlockTag::Stack(GroupId::from_value(7))),
                Call::Free(0x20_0000, larger_layout()),
            ]
        );
    }

    #[test]
    fn a_failed_guard_restore_keeps_the_allocation() {
        let store = store(Some(0x20_0000));
        let model = model(store);
        let group = GroupId::from_value(7);
        let stack = model.allocate_stack(layout(65_536), group).unwrap();
        model.pages.state.lock().unwrap().map_result = false;
        unsafe { model.release_stack(stack, layout(65_536)) };
        assert_eq!(
            store.calls(),
            vec![Call::Allocate(larger_layout(), BlockTag::Stack(group))]
        );
    }

    #[test]
    fn a_heap_block_cannot_use_the_stack_release_route() {
        let store = store(Some(0x20_0000));
        let model = model(store);
        let group = GroupId::from_value(7);
        let heap = model.allocate_heap(layout(128), group).unwrap();
        model.pages.state.lock().unwrap().mapped = true;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            unsafe { model.release_stack(heap, layout(65_536)) };
        }));
        if cfg!(debug_assertions) {
            assert!(result.is_err(), "the debug guard accepted a heap block");
        } else {
            assert!(result.is_ok(), "the release build panicked");
        }
        assert_eq!(
            store.calls(),
            vec![Call::Allocate(layout(128), BlockTag::Group(group))]
        );
        assert_eq!(model.pages.calls(), vec![Call::IsMapped(0x1f_f000)]);
    }

    #[test]
    fn allocation_failure_does_not_touch_the_page_guard() {
        let store = store(None);
        let model = model(store);
        assert!(
            model
                .allocate_stack(layout(65_536), GroupId::from_value(7))
                .is_none()
        );
        assert!(model.pages.calls().is_empty());
    }

    #[test]
    fn an_overaligned_stack_request_is_refused_without_allocating() {
        let store = store(Some(0x20_0000));
        let model = model(store);
        let overaligned = Layout::from_size_align(65_536, 8192).unwrap();
        assert!(
            model
                .allocate_stack(overaligned, GroupId::from_value(7))
                .is_none()
        );
        assert!(store.calls().is_empty());
        assert!(model.pages.calls().is_empty());
    }
}
