use alloc::boxed::Box;
use alloc::vec::Vec;
use core::alloc::Layout;
use core::ptr::NonNull;
use crate::future::{Future, FutureOwner};
use crate::handle::FutureHandle;
use system::ipc::Message;
use crate::task::{GroupId, TaskHandle, TaskState, YieldReason};

pub(crate) trait ForWakingTasks: Send + Sync {
    fn wake_tasks(&self, handles: Vec<TaskHandle>);
}

pub(crate) trait ForRequestingResched: Send + Sync {
    fn request_resched(&self);
}

/// Owner-block memory for tasks, stacks and loaded images: `allocate_image`,
/// `allocate_stack` and `allocate_heap` stamp the owner by purpose,
/// `free_owned` returns one block, `sweep_group` frees the group's blocks.
/// See docs/rationale/group-stamped-program-memory.md.
pub(crate) trait ForGroupMemory: Send + Sync {
    fn allocate_image(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>>;

    fn allocate_stack(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>>;

    fn allocate_heap(&self, layout: Layout, group: GroupId) -> Option<NonNull<u8>>;

    /// Safety: the block came from this port with exactly this layout and is live.
    /// See docs/rationale/kernel-slab-heap.md.
    unsafe fn free_owned(&self, block: NonNull<u8>, layout: Layout);

    /// Safety: the group has no live member and no borrow into its blocks survives.
    /// See docs/rationale/group-stamped-program-memory.md.
    unsafe fn sweep_group(&self, group: GroupId);

    fn group_bytes(&self, group: GroupId) -> usize;
}

pub(crate) trait ForRegisteringFutures: Send + Sync {
    fn register(&self, future: Box<dyn Future + Send + Sync>, owner: FutureOwner) -> Option<FutureHandle>;
}

pub(crate) trait ForSettlingReceives: Send + Sync {
    fn deliver(&self, handle: FutureHandle, message: Message);
    fn abandon(&self, handle: FutureHandle);
    fn is_live(&self, handle: FutureHandle) -> bool;
}

pub trait ForCompletingExpiredTimers: Send + Sync {
    fn complete_timer_future(&self, handle: FutureHandle);
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum SwitchOutcome {
    Yielded(TaskHandle, YieldReason),
    Blocked(TaskHandle),
    Terminated(TaskHandle),
    Unchanged(TaskHandle),
}

pub trait ForSwitchingTaskContext: Send + Sync {
    fn switch_to_task(&self, handle: TaskHandle) -> SwitchOutcome;
}

pub trait ForReadingSystemTime: Send + Sync {
    fn now(&self) -> u64;
}

pub trait ForExpiringTimers: Send + Sync {
    fn pop_expired(&self, now: u64) -> Option<Vec<FutureHandle>>;
}

pub trait ForManagingTasks: Send + Sync {
    fn get_state(&self, handle: TaskHandle) -> TaskState;
    fn set_state(&self, handle: TaskHandle, state: TaskState);
    fn remove_task(&self, handle: TaskHandle);
}

pub(crate) trait ForReadingTaskRecords: Send + Sync {
    fn state(&self, task: TaskHandle) -> TaskState;
    fn group(&self, task: TaskHandle) -> Option<GroupId>;
    fn completion_future(&self, task: TaskHandle) -> Option<FutureHandle>;
    fn group_has_live_members(&self, group: GroupId) -> bool;
    fn mark_terminated(&self, task: TaskHandle);
}

pub(crate) trait ForSettlingCompletions: Send + Sync {
    fn owner_of(&self, completion: FutureHandle) -> Option<TaskHandle>;
    fn settle(&self, completion: FutureHandle, status: i32);
}

pub(crate) trait ForDiscardingTaskResources: Send + Sync {
    fn discard(&self, task: TaskHandle, spare_completion: Option<FutureHandle>);
}

pub(crate) trait ForRevokingIoGrants: Send + Sync {
    fn revoke(&self, task: TaskHandle);
}

pub(crate) trait ForReleasingGroupResources: Send + Sync {
    fn release(&self, group: GroupId);
}

pub(crate) trait ForReleasingGroupServices: Send + Sync {
    fn release_services(&self, group: GroupId);
}

pub(crate) trait ForRetiringTasks: Send + Sync {
    fn retire(&self, task: TaskHandle);
}
