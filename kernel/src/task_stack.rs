use core::alloc::Layout;
use core::ptr::NonNull;

use crate::platform::memory::MemoryModel;
use crate::task::GroupId;

#[cfg(target_pointer_width = "32")]
pub const STACK_WORDS: usize = 12288;
#[cfg(target_pointer_width = "64")]
pub const STACK_WORDS: usize = 8192;

#[cfg(target_pointer_width = "32")]
pub const STACK_WATERMARK: usize = 0xDEAD_BEEF;
#[cfg(target_pointer_width = "64")]
pub const STACK_WATERMARK: usize = 0xDEAD_BEEF_DEAD_BEEF;

pub(crate) const STACK_GUARD_BYTES: usize = 128;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum StackObservation {
    WithinBudget,
    SpillIntoGuard,
    Exhausted,
}

pub struct TaskStack {
    pointer: NonNull<usize>,
    deep_watermark: usize,
    memory: &'static dyn MemoryModel,
}

impl TaskStack {
    pub(crate) fn new(group: GroupId, memory: &'static dyn MemoryModel) -> TaskStack {
        let Some(pointer) = memory.allocate_stack(Self::layout(), group) else {
            panic!("cannot allocate a {} KiB task stack", Self::size_bytes_static() / 1024);
        };
        let stack = TaskStack {
            pointer: pointer.cast(),
            deep_watermark: 0,
            memory,
        };
        unsafe {
            core::slice::from_raw_parts_mut(stack.pointer.as_ptr(), STACK_WORDS).fill(STACK_WATERMARK);
        }
        stack
    }

    fn layout() -> Layout {
        Layout::array::<usize>(STACK_WORDS).unwrap()
    }

    fn size_bytes_static() -> usize {
        STACK_WORDS * core::mem::size_of::<usize>()
    }

    pub fn top(&self) -> usize {
        self.base() + self.size_bytes()
    }

    pub(crate) fn base(&self) -> usize {
        self.pointer.as_ptr().addr()
    }

    pub(crate) fn size_bytes(&self) -> usize {
        Self::size_bytes_static()
    }

    pub(crate) fn observe_depth(&mut self, suspended_sp: usize) -> usize {
        let depth = self.top().saturating_sub(suspended_sp) / core::mem::size_of::<usize>();
        let depth = core::cmp::min(depth, STACK_WORDS);
        if depth > self.deep_watermark {
            self.deep_watermark = depth;
        }
        self.deep_watermark
    }

    pub(crate) fn is_exhausted(&self) -> bool {
        self.deep_watermark == STACK_WORDS
    }

    #[cfg(test)]
    pub(crate) fn words(&self) -> &[usize] {
        unsafe { core::slice::from_raw_parts(self.pointer.as_ptr(), STACK_WORDS) }
    }
}

impl Drop for TaskStack {
    fn drop(&mut self) {
        unsafe { self.memory.release_stack(self.pointer.cast(), Self::layout()) };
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
    fn top_is_one_past_the_top() {
        let stack = TaskStack::new(GroupId::allocate(), model(fake_blocks()));
        assert_eq!(stack.top(), stack.base() + stack.size_bytes());
    }

    #[test]
    fn buffer_is_watermark_filled() {
        let stack = TaskStack::new(GroupId::allocate(), model(fake_blocks()));
        assert!(stack.words().iter().all(|w| *w == STACK_WATERMARK));
    }

    #[test]
    fn addresses_are_nonzero() {
        let stack = TaskStack::new(GroupId::allocate(), model(fake_blocks()));
        assert_ne!(stack.base(), 0);
        assert_ne!(stack.top(), 0);
    }

    #[test]
    fn fresh_stack_observes_zero_depth() {
        let mut stack = TaskStack::new(GroupId::allocate(), model(fake_blocks()));
        assert_eq!(stack.observe_depth(stack.top()), 0);
        assert!(!stack.is_exhausted());
    }

    #[test]
    fn depth_counts_from_the_suspended_pointer() {
        let mut stack = TaskStack::new(GroupId::allocate(), model(fake_blocks()));
        let two_words = 2 * core::mem::size_of::<usize>();
        assert_eq!(stack.observe_depth(stack.top() - two_words), 2);
    }

    #[test]
    fn depth_never_shrinks_once_observed() {
        let mut stack = TaskStack::new(GroupId::allocate(), model(fake_blocks()));
        assert_eq!(stack.observe_depth(stack.top() - core::mem::size_of::<usize>()), 1);
        assert_eq!(stack.observe_depth(stack.top()), 1);
    }

    #[test]
    fn depth_counts_past_unwritten_words() {
        let mut stack = TaskStack::new(GroupId::allocate(), model(fake_blocks()));
        let deep = 4096 / core::mem::size_of::<usize>();
        assert_eq!(stack.observe_depth(stack.top() - 4096), deep);
    }

    #[test]
    fn suspended_at_the_base_is_exhausted() {
        let mut stack = TaskStack::new(GroupId::allocate(), model(fake_blocks()));
        assert_eq!(stack.observe_depth(stack.base()), STACK_WORDS);
        assert!(stack.is_exhausted());
    }

    #[test]
    fn dropping_the_stack_frees_its_block() {
        let blocks = fake_blocks();
        let group = GroupId::allocate();
        assert_eq!(blocks.group_bytes(group), 0);
        {
            let _stack = TaskStack::new(group, model(blocks));
            assert_eq!(blocks.tags(group), vec![BlockTag::Stack(group)]);
            assert!(
                blocks.group_bytes(group) >= STACK_WORDS * core::mem::size_of::<usize>(),
                "a live stack is accounted to its group"
            );
        }
        assert_eq!(
            blocks.group_bytes(group),
            0,
            "the stack block returns to the allocator when the TaskStack drops"
        );
    }
}
