use crate::future::waitset::{AttachError, WaitsetFuture};
use crate::future::{Future, FutureOwner};
use crate::handle::FutureHandle;
use crate::kernel::kernel;
use crate::kernel_services::services;
use super::futures::FuturesHost;
use alloc::boxed::Box;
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
