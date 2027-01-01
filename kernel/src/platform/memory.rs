use core::alloc::Layout;
use core::ptr::NonNull;

use crate::task::GroupId;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum BlockTag {
    Group(GroupId),
    Stack(GroupId),
}

/// Owner-block memory for tasks, stacks and loaded images: `allocate` stamps
/// the tag it is given (`Group` for images and heaps alike, `Stack` for task
/// stacks), `free` returns one block, `sweep` frees the group's blocks and
/// `group_bytes` counts a group's live blocks.
/// See docs/rationale/group-stamped-program-memory.md.
pub trait BlockStore: Send + Sync {
    fn allocate(&self, layout: Layout, tag: BlockTag) -> Option<NonNull<u8>>;

    /// Safety: the block came from this store with exactly this layout and is live.
    /// See docs/rationale/kernel-slab-heap.md.
    unsafe fn free(&self, block: NonNull<u8>, layout: Layout);

    /// Safety: the group has no live member and no borrow into its blocks survives.
    /// See docs/rationale/group-stamped-program-memory.md.
    unsafe fn sweep(&self, group: GroupId);

    fn group_bytes(&self, group: GroupId) -> usize;
}

/// What the kernel asks of memory: one image block, one stack block, one heap
/// block per request, one release, one group destroy and one group byte count.
/// It states no page size, no address space and no permission; a model that
/// needs any of those grows an operation in the step that calls it.
/// See docs/rationale/group-stamped-program-memory.md.
pub trait MemoryModel: Send + Sync {
    fn new(store: &'static dyn BlockStore) -> Self
    where
        Self: Sized;

    fn allocate_image(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>>;

    fn allocate_stack(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>>;

    fn allocate_heap(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>>;

    /// Safety: the block came from this model with exactly this layout and is live.
    /// See docs/rationale/kernel-slab-heap.md.
    unsafe fn release(&self, block: NonNull<u8>, layout: Layout);

    /// Safety: the stack came from this model with exactly this layout and is live.
    /// See docs/rationale/guarded-stack-memory.md.
    unsafe fn release_stack(&self, block: NonNull<u8>, layout: Layout) {
        unsafe { self.release(block, layout) };
    }

    /// Safety: the group has no live member and no borrow into its blocks survives.
    /// See docs/rationale/group-stamped-program-memory.md.
    unsafe fn destroy(&self, group: GroupId);

    fn group_bytes(&self, group: GroupId) -> usize;
}
