use crate::future::waitset::{AttachError, WaitsetFuture};
use crate::future::{Future, FutureOwner};
use crate::handle::FutureHandle;
use crate::kernel::kernel;
use crate::kernel_services::services;
use crate::memory::free_list_allocator::BlockOwner;
use crate::task::GroupId;
use super::futures::FuturesHost;
use super::memory::MemoryHost;
use super::rom::RomHost;
use alloc::boxed::Box;
use core::alloc::Layout;
use system::error::ErrorCode;
use system::rom::RomRef;
use system::waitset::WaitEvent;

pub(crate) fn current_group_owner() -> FutureOwner {
    let caller = kernel().execution_state.current_task();
    services()
        .task_manager
        .borrow()
        .get_group(caller)
        .map(FutureOwner::Group)
        .unwrap_or(FutureOwner::Kernel)
}

pub(crate) struct KernelFuturesHost;

impl FuturesHost for KernelFuturesHost {
    fn is_waitset(&self, handle: FutureHandle) -> bool {
        services().future_registry.borrow_mut().is_waitset(handle)
    }

    fn wait_future(&self, handle: FutureHandle) -> Result<Box<dyn Future + Send + Sync>, ()> {
        kernel().wait_future(handle).map_err(|_| ())
    }

    fn is_completed(&self, handle: FutureHandle) -> bool {
        kernel().is_future_completed(handle)
    }

    fn wait_waitset(&self, set: FutureHandle) -> Result<WaitEvent, ()> {
        kernel().wait_waitset(set).map_err(|_| ())
    }

    fn create_waitset(&self) -> Option<FutureHandle> {
        let caller = kernel().execution_state.current_task();
        services()
            .future_registry
            .borrow_mut()
            .register(Box::new(WaitsetFuture::owned_by(caller)), current_group_owner())
    }

    fn attach(&self, set: FutureHandle, child: FutureHandle, tag: u32) -> Result<(), AttachError> {
        services().future_registry.borrow_mut().attach(set, child, tag)
    }

    fn detach(&self, set: FutureHandle, child: FutureHandle) -> Result<(), AttachError> {
        services().future_registry.borrow_mut().detach(set, child)
    }

    fn drop_waitset(&self, set: FutureHandle) {
        services().future_registry.borrow_mut().drop_waitset(set);
    }
}

pub(crate) struct KernelMemoryHost;

impl MemoryHost for KernelMemoryHost {
    /// The block is stamped with the caller's loaded-image group so the group's
    /// last-member sweep reclaims it. See docs/rationale/group-stamped-program-memory.md.
    fn alloc_for_caller_group(&self, layout: Layout) -> usize {
        let caller = kernel().execution_state.current_task();
        let Some(group) = services().task_manager.borrow().get_group(caller) else {
            return 0;
        };
        (unsafe { services().memory_manager.alloc_with_owner(layout, BlockOwner::Group(group.value())) }) as usize
    }

    /// The pointer and layout the allocator handed out; the allocator matches the
    /// pointer against its ledger. See docs/rationale/group-stamped-program-memory.md.
    fn dealloc_owned(&self, ptr: usize, layout: Layout) {
        unsafe { services().memory_manager.dealloc_owned(ptr as *mut u8, layout) };
    }
}

fn caller_group() -> Option<GroupId> {
    match current_group_owner() {
        FutureOwner::Group(group) => Some(group),
        _ => None,
    }
}

pub(crate) struct KernelRomHost;

impl RomHost for KernelRomHost {
    fn map(&self) -> Result<RomRef, ErrorCode> {
        match caller_group() {
            Some(group) => crate::rom::map(group),
            None => Err(ErrorCode::RomNotOwner),
        }
    }

    fn release(&self) -> Result<usize, ErrorCode> {
        match caller_group() {
            Some(group) => crate::rom::release(group),
            None => Err(ErrorCode::RomNotOwner),
        }
    }
}
