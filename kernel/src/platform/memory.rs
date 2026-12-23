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
