use crate::future::{Future, FutureOwner};
use crate::handle::FutureHandle;
use crate::ipc::mailbox_manager::MailboxPorts;
use crate::ipc::message_future::IpcMessageFuture;
use crate::kernel_cell::KernelCell;
use crate::ports::driven::{ForRegisteringFutures, ForSettlingReceives};
use alloc::boxed::Box;
use alloc::vec::Vec;
use system::ipc::Message;

pub(crate) struct FakeFutures;

impl ForRegisteringFutures for FakeFutures {
    fn register(
        &self,
        future: Box<dyn Future + Send + Sync>,
        _owner: FutureOwner,
    ) -> Option<FutureHandle> {
        let handle = FutureHandle::new(*FAKE_NEXT_INDEX.borrow_mut(), 0);
        *FAKE_NEXT_INDEX.borrow_mut() += 1;
        FAKE_LIVE.borrow_mut().push(handle);
        FAKE_REGISTERED.borrow_mut().push((handle, future));
        Some(handle)
    }
}

impl ForSettlingReceives for FakeFutures {
    fn deliver(&self, handle: FutureHandle, message: Message) {
        FAKE_DELIVERED.borrow_mut().push((handle, message));
    }

    fn abandon(&self, handle: FutureHandle) {
        FAKE_ABANDONED.borrow_mut().push(handle);
        FAKE_LIVE.borrow_mut().retain(|live| *live != handle);
    }

    fn is_live(&self, handle: FutureHandle) -> bool {
        FAKE_LIVE.borrow().contains(&handle)
    }
}

pub(crate) static FAKE_FUTURES: FakeFutures = FakeFutures;
static FAKE_NEXT_INDEX: KernelCell<u16> = KernelCell::new(1);
pub(crate) static FAKE_LIVE: KernelCell<Vec<FutureHandle>> = KernelCell::new(Vec::new());
pub(crate) static FAKE_REGISTERED: KernelCell<Vec<(FutureHandle, Box<dyn Future + Send + Sync>)>> =
    KernelCell::new(Vec::new());
pub(crate) static FAKE_DELIVERED: KernelCell<Vec<(FutureHandle, Message)>> =
    KernelCell::new(Vec::new());
pub(crate) static FAKE_ABANDONED: KernelCell<Vec<FutureHandle>> = KernelCell::new(Vec::new());

pub(crate) fn fake_ports() -> MailboxPorts {
    MailboxPorts::new(&FAKE_FUTURES, &FAKE_FUTURES)
}

pub(crate) fn reset_fakes() {
    FAKE_LIVE.borrow_mut().clear();
    FAKE_REGISTERED.borrow_mut().clear();
    FAKE_DELIVERED.borrow_mut().clear();
    FAKE_ABANDONED.borrow_mut().clear();
}

pub(crate) fn take_registered() -> Vec<(FutureHandle, Box<dyn Future + Send + Sync>)> {
    core::mem::take(FAKE_REGISTERED.borrow_mut())
}

pub(crate) fn take_delivered() -> Vec<(FutureHandle, Message)> {
    core::mem::take(FAKE_DELIVERED.borrow_mut())
}

pub(crate) fn take_abandoned() -> Vec<FutureHandle> {
    core::mem::take(FAKE_ABANDONED.borrow_mut())
}

pub(crate) fn fake_kill(handle: FutureHandle) {
    FAKE_LIVE.borrow_mut().retain(|live| *live != handle);
}

pub(crate) fn registered_future(
    registered: &[(FutureHandle, Box<dyn Future + Send + Sync>)],
    handle: FutureHandle,
) -> Option<&IpcMessageFuture> {
    registered
        .iter()
        .find(|(registered_handle, _)| *registered_handle == handle)
        .map(|(_, future)| {
            future
                .as_any()
                .downcast_ref::<IpcMessageFuture>()
                .unwrap()
        })
}
