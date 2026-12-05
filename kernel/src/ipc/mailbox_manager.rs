use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use alloc::boxed::Box;
use crate::collections::arena::{ARENA_MAX_SLOTS, GenerationalArena};
#[cfg(test)]
use crate::future::Future;
use crate::future::FutureOwner;
use crate::handle::{FutureHandle, Handle};
use crate::ipc::errors::{IpcReceiveError, IpcSendError};
use crate::ipc::message_future::IpcMessageFuture;
use crate::ipc::mailbox::Mailbox;
use crate::irq_guard::IrqCell;
use crate::ports::driven::ForNotifyingFutures;
use crate::task::TaskHandle;
use system::ipc::Message;

#[cfg(test)]
struct NoopNotifier;
#[cfg(test)]
impl ForNotifyingFutures for NoopNotifier {
    fn register(
        &self,
        _future: Box<dyn Future + Send + Sync>,
        _owner: FutureOwner,
    ) -> Option<FutureHandle> {
        None
    }
    fn notify(&self, _handle: FutureHandle) {}
    fn complete_ipc_message(&self, _handle: FutureHandle, _message: Message) {}
    fn abandon(&self, _handle: FutureHandle) {}
    fn is_live(&self, _handle: FutureHandle) -> bool {
        false
    }
}

#[cfg(test)]
static NOOP_NOTIFIER: NoopNotifier = NoopNotifier;

pub(crate) type MailboxHandle = Handle;

static MAILBOX_SECTION: IrqCell = IrqCell::new("mailbox_manager");

pub(crate) struct MailboxManager {
    mailboxes: GenerationalArena<Mailbox>,
    waiters: BTreeMap<MailboxHandle, Vec<FutureHandle>>,
    notifier: &'static dyn ForNotifyingFutures,
}

impl MailboxManager {
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Self {
            mailboxes: GenerationalArena::new(ARENA_MAX_SLOTS),
            waiters: BTreeMap::new(),
            notifier: &NOOP_NOTIFIER,
        }
    }

    pub(crate) fn new_with_notifier(notifier: &'static dyn ForNotifyingFutures) -> Self {
        Self {
            mailboxes: GenerationalArena::new(ARENA_MAX_SLOTS),
            waiters: BTreeMap::new(),
            notifier,
        }
    }

    pub(crate) fn create(&mut self) -> MailboxHandle {
        self.mailboxes.add(Mailbox::new()).unwrap()
    }

    pub(crate) fn remove(&mut self, handle: MailboxHandle) {
        let parked = self.waiters.remove(&handle).unwrap_or_default();
        for future in parked {
            self.notifier.abandon(future);
        }
        let _ = self.mailboxes.remove(handle);
    }

    pub(crate) fn push_back(&mut self, handle: MailboxHandle, message: Message) -> Result<(), IpcSendError> {
        let _section = MAILBOX_SECTION.acquire();
        let queued = match self.mailboxes.borrow_mut(handle) {
            Ok(mailbox) => mailbox.push_back(message),
            Err(_) => return Err(IpcSendError::ConnectionNotFound),
        };
        match queued {
            Ok(()) => {
                self.notify_waiters(handle);
                Ok(())
            }
            Err(()) => Err(IpcSendError::ConnectionCongested),
        }
    }

    pub(crate) fn pop_front_async(
        &mut self,
        handle: MailboxHandle,
        owner: FutureOwner,
        caller: TaskHandle,
    ) -> Option<FutureHandle> {
        let _section = MAILBOX_SECTION.acquire();
        if let Ok(mailbox) = self.mailboxes.borrow_mut(handle) {
            if let Some(msg) = mailbox.peek_front() {
                let registered = self
                    .notifier
                    .register(Box::new(IpcMessageFuture::with_message(caller, msg)), owner);
                if registered.is_some() {
                    mailbox.pop_front();
                }
                registered
            } else {
                let fh = self
                    .notifier
                    .register(Box::new(IpcMessageFuture::owned_by(caller)), owner)?;
                self.waiters.entry(handle).or_default().push(fh);
                Some(fh)
            }
        } else {
            self.notifier.register(
                Box::new(IpcMessageFuture::with_error(caller, IpcReceiveError::MailboxNotAvailable)),
                owner,
            )
        }
    }

    pub(crate) fn discard_futures(&mut self, handles: &[FutureHandle]) {
        let _section = MAILBOX_SECTION.acquire();
        for parked in self.waiters.values_mut() {
            parked.retain(|future| !handles.contains(future));
        }
        self.waiters.retain(|_, parked| !parked.is_empty());
    }

    fn notify_waiters(&mut self, handle: MailboxHandle) {
        let notifier = self.notifier;
        if let Some(waiters) = self.waiters.get_mut(&handle) {
            waiters.retain(|future| notifier.is_live(*future));
            while !waiters.is_empty() {
                if let Ok(mailbox) = self.mailboxes.borrow_mut(handle) {
                    if let Some(msg) = mailbox.pop_front() {
                        let fh = waiters.remove(0);
                        self.notifier.complete_ipc_message(fh, msg);
                        self.notifier.notify(fh);
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel_services::init as init_services;
    use crate::kernel_services::services;
    use crate::kernel_services::FutureRegistryNotifierUseCase;
    use crate::ports::driven::ForNotifyingFutures;
    use alloc::boxed::Box;

    fn real_notifier() -> &'static dyn ForNotifyingFutures {
        init_services();
        Box::leak(Box::new(FutureRegistryNotifierUseCase {
            future_registry: services().future_registry,
        })) as &'static dyn ForNotifyingFutures
    }

    #[test]
    fn test_create_remove() {
        let mut manager = MailboxManager::new();
        let handle = manager.create();
        
        // Check that we can borrow it (indirectly verifying it's valid)
        assert!(manager.mailboxes.borrow(handle).is_ok());
        
        manager.remove(handle);
        
        // Check that it's now invalid
        assert!(manager.mailboxes.borrow(handle).is_err());
    }

    #[test]
    fn test_ipc_message_future_carries_envelope() {
        use crate::future::Future;
        use system::ipc::MESSAGE_PAYLOAD_BYTES;
        let mut future = IpcMessageFuture::owned_by(TaskHandle::new(7, 0));
        assert!(!future.is_completed());
        let pattern: [u8; MESSAGE_PAYLOAD_BYTES] = core::array::from_fn(|i| (i * 3 + 1) as u8);
        let msg = Message::new(Handle::new(1, 1).pack() as u32, &pattern);
        future.complete(msg);
        assert!(future.is_completed());
        let delivered = future.result().unwrap();
        assert_eq!(delivered.conn(), Handle::new(1, 1).pack() as u32);
        assert_eq!(delivered.data(), &pattern);
    }

    #[test]
    fn test_pop_front_async() {
        use system::ipc::MESSAGE_PAYLOAD_BYTES;
        init_services();
        let notifier: &'static dyn ForNotifyingFutures =
            Box::leak(Box::new(FutureRegistryNotifierUseCase {
                future_registry: services().future_registry,
            })) as &'static dyn ForNotifyingFutures;
        let mut manager = MailboxManager::new_with_notifier(notifier);
        let handle = manager.create();
        
        // Case 1: Empty mailbox -> Pending
        let fh = manager.pop_front_async(handle, FutureOwner::Kernel, TaskHandle::new(7, 0)).unwrap();
        
        // Case 2: Data pushed -> Waiter notified
        let pattern: [u8; MESSAGE_PAYLOAD_BYTES] = core::array::from_fn(|i| (i ^ 0x5A) as u8);
        let msg = Message::new(Handle::new(1, 1).pack() as u32, &pattern);
        assert_eq!(manager.push_back(handle, msg), Ok(()));

        // Verify that the future now has the message
        let registry = services().future_registry.borrow_mut();
        let future_box = registry.borrow_mut(fh).unwrap();
        let ipc_future = future_box.as_any().downcast_ref::<IpcMessageFuture>().unwrap();
        let delivered = ipc_future.result().unwrap();
        assert_eq!(delivered.conn(), Handle::new(1, 1).pack() as u32);
        assert_eq!(delivered.data(), &pattern);
    }

    #[test]
    fn test_push_back_notifies_waiters() {
        use system::ipc::MESSAGE_PAYLOAD_BYTES;
        init_services();
        crate::scheduler::wire_scheduler_for_tests();
        let notifier: &'static dyn ForNotifyingFutures =
            Box::leak(Box::new(FutureRegistryNotifierUseCase {
                future_registry: services().future_registry,
            })) as &'static dyn ForNotifyingFutures;
        let mut manager = MailboxManager::new_with_notifier(notifier);
        let handle = manager.create();
        
        // 1. Create a blocked task
        let task = crate::task::Task::new("waiter", 0x1000, 0);
        let task_handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        services().task_manager.borrow_mut().set_state(task_handle, crate::task::TaskState::Blocked);
        
        // 2. pop_front_async to get a future
        let future_handle = manager.pop_front_async(handle, FutureOwner::Kernel, TaskHandle::new(7, 0)).unwrap();
        
        // 3. Register task as waiter for that future
        services().future_registry.borrow_mut().register_waiter(future_handle, task_handle);
        
        // 4. push_back should notify and wake the task
        let pattern: [u8; MESSAGE_PAYLOAD_BYTES] = [0xC3; MESSAGE_PAYLOAD_BYTES];
        let msg = Message::new(Handle::new(1, 1).pack() as u32, &pattern);
        assert_eq!(manager.push_back(handle, msg), Ok(()));

        assert_eq!(services().task_manager.borrow().get_state(task_handle), crate::task::TaskState::Ready);
    }

    #[test]
    fn delivery_makes_the_message_visible_and_wakes_the_waiter() {
        use crate::future::Future;
        use system::ipc::MESSAGE_PAYLOAD_BYTES;
        init_services();
        crate::scheduler::wire_scheduler_for_tests();
        let mut manager = MailboxManager::new_with_notifier(real_notifier());
        let handle = manager.create();

        let task = crate::task::Task::new("waiter", 0x1000, 0);
        let task_handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        services().task_manager.borrow_mut().set_state(task_handle, crate::task::TaskState::Blocked);

        let fh = manager.pop_front_async(handle, FutureOwner::Kernel, TaskHandle::new(7, 0)).unwrap();
        services().future_registry.borrow_mut().register_waiter(fh, task_handle);

        let msg = Message::new(Handle::new(1, 1).pack() as u32, &[0x77; MESSAGE_PAYLOAD_BYTES]);
        assert_eq!(manager.push_back(handle, msg), Ok(()));

        {
            let registry = services().future_registry.borrow_mut();
            let future_box = registry.borrow_mut(fh).unwrap();
            let ipc_future = future_box.as_any().downcast_ref::<IpcMessageFuture>().unwrap();
            assert!(ipc_future.is_completed());
            assert_eq!(ipc_future.result().unwrap().data(), &[0x77; MESSAGE_PAYLOAD_BYTES]);
        }
        assert_eq!(services().task_manager.borrow().get_state(task_handle), crate::task::TaskState::Ready);
    }

    #[test]
    fn test_push_back_rejects_at_depth_32() {
        let mut manager = MailboxManager::new();
        let handle = manager.create();
        let msg = Message::new(Handle::new(1, 1).pack() as u32, &[0xA5; system::ipc::MESSAGE_PAYLOAD_BYTES]);
        for _ in 0..32 {
            assert_eq!(manager.push_back(handle, msg), Ok(()));
        }
        assert_eq!(manager.push_back(handle, msg), Err(IpcSendError::ConnectionCongested));
    }

    #[test]
    fn test_congestion_recovers_after_pop() {
        let mut manager = MailboxManager::new();
        let handle = manager.create();
        let msg = Message::new(Handle::new(1, 1).pack() as u32, &[0x5A; system::ipc::MESSAGE_PAYLOAD_BYTES]);
        for _ in 0..32 {
            assert_eq!(manager.push_back(handle, msg), Ok(()));
        }
        assert_eq!(manager.push_back(handle, msg), Err(IpcSendError::ConnectionCongested));
        assert!(manager.mailboxes.borrow_mut(handle).unwrap().pop_front().is_some());
        assert_eq!(manager.push_back(handle, msg), Ok(()));
    }

    #[test]
    fn remove_consumes_the_futures_parked_on_the_mailbox() {
        let mut manager = MailboxManager::new_with_notifier(real_notifier());
        let handle = manager.create();
        let parked = manager.pop_front_async(handle, FutureOwner::Kernel, TaskHandle::new(7, 0)).unwrap();
        assert_eq!(services().future_registry.borrow_mut().get(parked), Some(false));

        manager.remove(handle);

        assert_eq!(services().future_registry.borrow_mut().get(parked), None);
    }

    #[test]
    fn discard_futures_prunes_parked_lists_by_identity() {
        use system::ipc::MESSAGE_PAYLOAD_BYTES;
        let mut manager = MailboxManager::new_with_notifier(real_notifier());
        let first = manager.create();
        let second = manager.create();
        let doomed = manager.pop_front_async(first, FutureOwner::Kernel, TaskHandle::new(7, 0)).unwrap();
        let survivor = manager.pop_front_async(second, FutureOwner::Kernel, TaskHandle::new(7, 0)).unwrap();

        manager.discard_futures(&[doomed]);

        assert!(manager.waiters.get(&first).is_none_or(|parked| parked.is_empty()));
        assert_eq!(manager.waiters.get(&second).unwrap(), &alloc::vec![survivor]);

        let msg = Message::new(Handle::new(1, 1).pack() as u32, &[0x2E; MESSAGE_PAYLOAD_BYTES]);
        assert_eq!(manager.push_back(second, msg), Ok(()));
        assert_eq!(services().future_registry.borrow_mut().get(survivor), Some(true));
    }

    #[test]
    fn notify_waiters_prunes_dead_handles_without_swallowing_the_message() {
        use system::ipc::MESSAGE_PAYLOAD_BYTES;
        let mut manager = MailboxManager::new_with_notifier(real_notifier());
        let handle = manager.create();
        let parked = manager.pop_front_async(handle, FutureOwner::Kernel, TaskHandle::new(7, 0)).unwrap();
        services().future_registry.borrow_mut().consume(parked).unwrap();

        let msg = Message::new(Handle::new(1, 1).pack() as u32, &[0x4C; MESSAGE_PAYLOAD_BYTES]);
        assert_eq!(manager.push_back(handle, msg), Ok(()));

        let fresh = manager.pop_front_async(handle, FutureOwner::Kernel, TaskHandle::new(8, 0)).unwrap();
        let registry = services().future_registry.borrow_mut();
        let future_box = registry.borrow_mut(fresh).unwrap();
        let ipc_future = future_box.as_any().downcast_ref::<IpcMessageFuture>().unwrap();
        let delivered = ipc_future.result().unwrap();
        assert_eq!(delivered.data(), &[0x4C; MESSAGE_PAYLOAD_BYTES]);
    }
}
