use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use alloc::boxed::Box;
use crate::collections::arena::{ARENA_MAX_SLOTS, GenerationalArena};
use crate::future::FutureOwner;
use crate::handle::{FutureHandle, Handle};
use crate::ipc::errors::{IpcReceiveError, IpcSendError};
use crate::ipc::message_future::IpcMessageFuture;
use crate::ipc::mailbox::Mailbox;
use crate::irq_guard::IrqCell;
use crate::ports::driven::{ForRegisteringFutures, ForSettlingReceives};
use crate::task::TaskHandle;
use system::ipc::Message;

pub(crate) type MailboxHandle = Handle;

#[derive(Copy, Clone)]
pub(crate) struct MailboxPorts {
    registrar: &'static dyn ForRegisteringFutures,
    receives: &'static dyn ForSettlingReceives,
}

impl MailboxPorts {
    pub(crate) fn new(
        registrar: &'static dyn ForRegisteringFutures,
        receives: &'static dyn ForSettlingReceives,
    ) -> Self {
        Self { registrar, receives }
    }

    pub(crate) fn registrar(&self) -> &'static dyn ForRegisteringFutures {
        self.registrar
    }
}

static MAILBOX_SECTION: IrqCell = IrqCell::new("mailbox_manager");

pub(crate) struct MailboxManager {
    mailboxes: GenerationalArena<Mailbox>,
    waiters: BTreeMap<MailboxHandle, Vec<FutureHandle>>,
    ports: MailboxPorts,
}

impl MailboxManager {
    pub(crate) fn new_with_ports(ports: MailboxPorts) -> Self {
        Self {
            mailboxes: GenerationalArena::new(ARENA_MAX_SLOTS),
            waiters: BTreeMap::new(),
            ports,
        }
    }

    pub(crate) fn create(&mut self) -> MailboxHandle {
        self.mailboxes.add(Mailbox::new()).unwrap()
    }

    pub(crate) fn remove(&mut self, handle: MailboxHandle) {
        let parked = self.waiters.remove(&handle).unwrap_or_default();
        for future in parked {
            self.ports.receives.abandon(future);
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
                    .ports
                    .registrar
                    .register(Box::new(IpcMessageFuture::with_message(caller, msg)), owner);
                if registered.is_some() {
                    mailbox.pop_front();
                }
                registered
            } else {
                let fh = self
                    .ports
                    .registrar
                    .register(Box::new(IpcMessageFuture::owned_by(caller)), owner)?;
                self.waiters.entry(handle).or_default().push(fh);
                Some(fh)
            }
        } else {
            self.ports.registrar.register(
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
        let receives = self.ports.receives;
        if let Some(waiters) = self.waiters.get_mut(&handle) {
            waiters.retain(|future| receives.is_live(*future));
            while !waiters.is_empty() {
                if let Ok(mailbox) = self.mailboxes.borrow_mut(handle) {
                    if let Some(msg) = mailbox.pop_front() {
                        let fh = waiters.remove(0);
                        receives.deliver(fh, msg);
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
    use crate::ipc::fake_futures::{
        FAKE_LIVE, fake_kill, fake_ports, reset_fakes, take_abandoned, take_delivered,
        take_registered,
    };
    use crate::kernel_services::{FutureRegistryReceiver, FutureRegistryRegistrar};
    use crate::kernel_services::{init as init_services, services};

    fn fake_manager() -> MailboxManager {
        reset_fakes();
        MailboxManager::new_with_ports(fake_ports())
    }

    fn real_ports() -> MailboxPorts {
        init_services();
        let registrar: &'static dyn ForRegisteringFutures = Box::leak(Box::new(FutureRegistryRegistrar {
            future_registry: services().future_registry,
        })) as &'static dyn ForRegisteringFutures;
        let receives: &'static dyn ForSettlingReceives = Box::leak(Box::new(FutureRegistryReceiver {
            future_registry: services().future_registry,
        })) as &'static dyn ForSettlingReceives;
        MailboxPorts::new(registrar, receives)
    }

    #[test]
    fn test_create_remove() {
        let mut manager = fake_manager();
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
        let mut manager = fake_manager();
        take_registered();
        take_delivered();
        let handle = manager.create();
        
        // Case 1: Empty mailbox -> Pending
        let fh = manager.pop_front_async(handle, FutureOwner::Kernel, TaskHandle::new(7, 0)).unwrap();
        assert_eq!(manager.waiters.get(&handle).unwrap(), &alloc::vec![fh]);
        assert_eq!(take_registered().len(), 1);
        
        // Case 2: Data pushed -> Waiter delivered the envelope
        let pattern: [u8; MESSAGE_PAYLOAD_BYTES] = core::array::from_fn(|i| (i ^ 0x5A) as u8);
        let msg = Message::new(Handle::new(1, 1).pack() as u32, &pattern);
        assert_eq!(manager.push_back(handle, msg), Ok(()));

        let delivered = take_delivered();
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].0, fh);
        assert_eq!(delivered[0].1.conn(), Handle::new(1, 1).pack() as u32);
        assert_eq!(delivered[0].1.data(), &pattern);
    }

    #[test]
    fn test_push_back_delivers_to_parked_waiters_in_park_order() {
        use system::ipc::MESSAGE_PAYLOAD_BYTES;
        let mut manager = fake_manager();
        take_delivered();
        let handle = manager.create();
        let first = manager.pop_front_async(handle, FutureOwner::Kernel, TaskHandle::new(7, 0)).unwrap();
        let second = manager.pop_front_async(handle, FutureOwner::Kernel, TaskHandle::new(8, 0)).unwrap();

        let pattern: [u8; MESSAGE_PAYLOAD_BYTES] = [0xC3; MESSAGE_PAYLOAD_BYTES];
        let msg = Message::new(Handle::new(1, 1).pack() as u32, &pattern);
        assert_eq!(manager.push_back(handle, msg), Ok(()));

        let delivered = take_delivered();
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].0, first);
        assert_eq!(delivered[0].1.data(), &pattern);

        assert_eq!(manager.push_back(handle, msg), Ok(()));
        let delivered = take_delivered();
        assert_eq!(delivered[0].0, second);
    }

    #[test]
    fn two_queued_messages_reach_two_parked_receives_in_order() {
        use system::ipc::MESSAGE_PAYLOAD_BYTES;
        let mut manager = fake_manager();
        take_delivered();
        let handle = manager.create();
        let first = manager.pop_front_async(handle, FutureOwner::Kernel, TaskHandle::new(7, 0)).unwrap();
        let second = manager.pop_front_async(handle, FutureOwner::Kernel, TaskHandle::new(8, 0)).unwrap();

        let pushed = Message::new(Handle::new(1, 1).pack() as u32, &[0x50; MESSAGE_PAYLOAD_BYTES]);
        let reply = Message::new(Handle::new(1, 1).pack() as u32, &[0x52; MESSAGE_PAYLOAD_BYTES]);
        assert_eq!(manager.push_back(handle, pushed), Ok(()));
        assert_eq!(manager.push_back(handle, reply), Ok(()));

        let delivered = take_delivered();
        assert_eq!(delivered.len(), 2);
        assert_eq!(delivered[0].0, first);
        assert_eq!(delivered[0].1.data(), &[0x50; MESSAGE_PAYLOAD_BYTES]);
        assert_eq!(delivered[1].0, second);
        assert_eq!(delivered[1].1.data(), &[0x52; MESSAGE_PAYLOAD_BYTES]);
    }

    #[test]
    fn test_push_back_rejects_at_depth_32() {
        let mut manager = fake_manager();
        let handle = manager.create();
        let msg = Message::new(Handle::new(1, 1).pack() as u32, &[0xA5; system::ipc::MESSAGE_PAYLOAD_BYTES]);
        for _ in 0..32 {
            assert_eq!(manager.push_back(handle, msg), Ok(()));
        }
        assert_eq!(manager.push_back(handle, msg), Err(IpcSendError::ConnectionCongested));
    }

    #[test]
    fn test_congestion_recovers_after_pop() {
        let mut manager = fake_manager();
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
        let mut manager = fake_manager();
        take_abandoned();
        let handle = manager.create();
        let parked = manager.pop_front_async(handle, FutureOwner::Kernel, TaskHandle::new(7, 0)).unwrap();
        assert!(FAKE_LIVE.borrow().contains(&parked));

        manager.remove(handle);

        assert!(!FAKE_LIVE.borrow().contains(&parked));
        assert_eq!(take_abandoned(), alloc::vec![parked]);
    }

    #[test]
    fn discard_futures_prunes_parked_lists_by_identity() {
        use system::ipc::MESSAGE_PAYLOAD_BYTES;
        let mut manager = fake_manager();
        take_delivered();
        let first = manager.create();
        let second = manager.create();
        let doomed = manager.pop_front_async(first, FutureOwner::Kernel, TaskHandle::new(7, 0)).unwrap();
        let survivor = manager.pop_front_async(second, FutureOwner::Kernel, TaskHandle::new(7, 0)).unwrap();

        manager.discard_futures(&[doomed]);

        assert!(manager.waiters.get(&first).is_none_or(|parked| parked.is_empty()));
        assert_eq!(manager.waiters.get(&second).unwrap(), &alloc::vec![survivor]);

        let msg = Message::new(Handle::new(1, 1).pack() as u32, &[0x2E; MESSAGE_PAYLOAD_BYTES]);
        assert_eq!(manager.push_back(second, msg), Ok(()));
        let delivered = take_delivered();
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].0, survivor);
    }

    #[test]
    fn notify_waiters_prunes_dead_handles_without_swallowing_the_message() {
        use system::ipc::MESSAGE_PAYLOAD_BYTES;
        let mut manager = fake_manager();
        take_delivered();
        take_registered();
        let handle = manager.create();
        let parked = manager.pop_front_async(handle, FutureOwner::Kernel, TaskHandle::new(7, 0)).unwrap();
        fake_kill(parked);

        let msg = Message::new(Handle::new(1, 1).pack() as u32, &[0x4C; MESSAGE_PAYLOAD_BYTES]);
        assert_eq!(manager.push_back(handle, msg), Ok(()));
        assert!(take_delivered().is_empty());

        let fresh = manager.pop_front_async(handle, FutureOwner::Kernel, TaskHandle::new(8, 0)).unwrap();
        assert!(FAKE_LIVE.borrow().contains(&fresh));
        let registered = take_registered();
        let carried = registered.last().unwrap().1.as_any().downcast_ref::<IpcMessageFuture>().unwrap();
        assert_eq!(carried.result().unwrap().data(), &[0x4C; MESSAGE_PAYLOAD_BYTES]);
    }

    #[test]
    fn a_parked_receive_buries_the_next_message_and_the_one_after_reaches_the_next_parked_future() {
        use crate::future::Future;
        use system::ipc::MESSAGE_PAYLOAD_BYTES;
        init_services();
        crate::scheduler::wire_scheduler_for_tests();
        let mut manager = MailboxManager::new_with_ports(real_ports());
        let handle = manager.create();

        let first = manager.pop_front_async(handle, FutureOwner::Kernel, TaskHandle::new(7, 0)).unwrap();
        let second = manager.pop_front_async(handle, FutureOwner::Kernel, TaskHandle::new(8, 0)).unwrap();

        assert_eq!(manager.push_back(handle, Message::new(0x11, &[0x31; MESSAGE_PAYLOAD_BYTES])), Ok(()));
        assert!(manager.mailboxes.borrow(handle).unwrap().peek_front().is_none());
        {
            let registry = services().future_registry.borrow_mut();
            let future = registry.borrow_mut(first).unwrap();
            let ipc_future = future.as_any().downcast_ref::<IpcMessageFuture>().unwrap();
            assert!(ipc_future.is_completed());
            assert_eq!(ipc_future.result().unwrap().data(), &[0x31; MESSAGE_PAYLOAD_BYTES]);
        }

        assert_eq!(manager.push_back(handle, Message::new(0x11, &[0x32; MESSAGE_PAYLOAD_BYTES])), Ok(()));
        {
            let registry = services().future_registry.borrow_mut();
            let future = registry.borrow_mut(second).unwrap();
            let ipc_future = future.as_any().downcast_ref::<IpcMessageFuture>().unwrap();
            assert!(ipc_future.is_completed());
            assert_eq!(ipc_future.result().unwrap().data(), &[0x32; MESSAGE_PAYLOAD_BYTES]);
        }
    }

    #[test]
    fn delivery_makes_the_message_visible_and_wakes_the_waiter() {
        use crate::future::Future;
        use system::ipc::MESSAGE_PAYLOAD_BYTES;
        init_services();
        crate::scheduler::wire_scheduler_for_tests();
        let mut manager = MailboxManager::new_with_ports(real_ports());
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
}
