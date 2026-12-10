use crate::future::{FutureOwner, FutureRegistry};
use crate::ipc::ipc_manager::IpcManager;
use crate::ipc::mailbox_manager::MailboxPorts;
use crate::kernel_cell::KernelCell;
use crate::memory::memory_manager::{MEMORY_MANAGER, MemoryManager};
use crate::once::Once;
use crate::platform::platform::Platform;
use crate::scheduler::TimerManager;
use crate::state::ReschedFlag;
use crate::task_manager::TaskManager;
use crate::ports::driven::{ForRegisteringFutures, ForRequestingResched, ForSettlingReceives, ForWakingTasks};
use crate::future::Future;
use crate::handle::FutureHandle;
use system::ipc::Message;
use alloc::boxed::Box;
use alloc::vec::Vec;

// === Port implementations (UseCases) ===

struct NoopWaker;

impl ForWakingTasks for NoopWaker {
    fn wake_tasks(&self, _handles: Vec<crate::task::TaskHandle>) {}
}

struct SchedulerWakerUseCase<P: Platform> {
    resched: &'static dyn ForRequestingResched,
    scheduler: &'static crate::kernel_cell::KernelCell<crate::scheduler::ActiveScheduler<P>>,
    marker: core::marker::PhantomData<P>,
}

impl<P: Platform> ForWakingTasks for SchedulerWakerUseCase<P> {
    fn wake_tasks(&self, handles: Vec<crate::task::TaskHandle>) {
        self.scheduler.borrow_mut().wake_tasks(handles);
        self.resched.request_resched();
    }
}

pub(crate) fn register_scheduler_waker<P: Platform>() {
    let waker = Box::leak(Box::new(SchedulerWakerUseCase::<P> {
        resched: services().resched as &dyn ForRequestingResched,
        scheduler: crate::scheduler::scheduler::<P>(),
        marker: core::marker::PhantomData,
    })) as &'static dyn ForWakingTasks;
    services()
        .future_registry
        .borrow_mut()
        .set_wake_controller(waker);
}

pub(crate) struct FutureRegistryRegistrar {
    pub(crate) future_registry: &'static KernelCell<FutureRegistry>,
}

impl ForRegisteringFutures for FutureRegistryRegistrar {
    fn register(
        &self,
        future: Box<dyn Future + Send + Sync>,
        owner: FutureOwner,
    ) -> Option<FutureHandle> {
        self.future_registry.borrow_mut().register(future, owner)
    }
}

pub(crate) struct FutureRegistryReceiver {
    pub(crate) future_registry: &'static KernelCell<FutureRegistry>,
}

impl ForSettlingReceives for FutureRegistryReceiver {
    fn deliver(&self, handle: FutureHandle, message: Message) {
        self.future_registry.borrow_mut().deliver(handle, message);
    }

    fn abandon(&self, handle: FutureHandle) {
        let _ = self.future_registry.borrow_mut().consume(handle);
    }

    fn is_live(&self, handle: FutureHandle) -> bool {
        self.future_registry.borrow_mut().is_live(handle)
    }
}

// === KernelServices ===

pub(crate) struct KernelServices {
    pub(crate) task_manager: &'static KernelCell<TaskManager>,
    pub(crate) future_registry: &'static KernelCell<FutureRegistry>,
    pub(crate) ipc_manager: &'static KernelCell<IpcManager>,
    pub(crate) timer_manager: &'static KernelCell<TimerManager>,
    pub(crate) memory_manager: &'static MemoryManager,
    pub(crate) resched: &'static ReschedFlag,
}

static KERNEL_SERVICES: Once<KernelServices> = Once::new();

pub(crate) fn init() {
    let create_services = || {
        // Leak all KernelCells so the use cases can hold safe &'static
        // references to them. KernelCell<T> contains an UnsafeCell<T> with
        // no Drop, so leaking the wrapper is safe — the T lives for the
        // duration of the process (KERNEL_SERVICES is a static).
        let task_manager = Box::leak(Box::new(KernelCell::new(TaskManager::new())));
        let resched = Box::leak(Box::new(ReschedFlag::new()));
        let wake_controller = Box::leak(Box::new(NoopWaker)) as &'static dyn ForWakingTasks;
        let future_registry = Box::leak(Box::new(KernelCell::new(
            FutureRegistry::new_with_wake_controller(wake_controller),
        )));
        let registrar = Box::leak(Box::new(FutureRegistryRegistrar {
            future_registry: future_registry,
        })) as &'static dyn ForRegisteringFutures;
        let receives = Box::leak(Box::new(FutureRegistryReceiver {
            future_registry: future_registry,
        })) as &'static dyn ForSettlingReceives;
        let timer_manager = Box::leak(Box::new(KernelCell::new(TimerManager::new())));
        let ipc_manager = Box::leak(Box::new(KernelCell::new(IpcManager::new(MailboxPorts::new(registrar, receives)))));

        KernelServices {
            task_manager,
            future_registry,
            ipc_manager,
            timer_manager,
            memory_manager: &MEMORY_MANAGER,
            resched,
        }
    };

    #[cfg(not(test))]
    KERNEL_SERVICES.call_once(create_services);

    #[cfg(test)]
    {
        static TEST_INIT: std::sync::OnceLock<()> = std::sync::OnceLock::new();
        TEST_INIT.get_or_init(|| {
            KERNEL_SERVICES.call_once(create_services);
            register_scheduler_waker::<crate::kernel::tests::TestPlatform>();
        });
    }
}

pub(crate) fn services() -> &'static KernelServices {
    KERNEL_SERVICES.get().expect("KernelServices not initialized")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::Task;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct RecordingResched {
        requests: AtomicUsize,
    }
    impl ForRequestingResched for RecordingResched {
        fn request_resched(&self) {
            self.requests.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn the_waker_requests_a_resched_through_the_port() {
        let recorder = Box::leak(Box::new(RecordingResched { requests: AtomicUsize::new(0) }));
        let waker = SchedulerWakerUseCase::<crate::kernel::tests::TestPlatform> {
            resched: recorder,
            scheduler: crate::scheduler::scheduler::<crate::kernel::tests::TestPlatform>(),
            marker: core::marker::PhantomData,
        };

        waker.wake_tasks(Vec::new());

        assert_eq!(recorder.requests.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn init_and_access_services() {
        init();
        let s = services();

        let task = Task::new("test", 0x1000, 0);
        let handle = s.task_manager.borrow_mut().add_task(task).unwrap();
        assert_eq!(s.task_manager.borrow().get_state(handle), crate::task::TaskState::Created);

        let future = alloc::boxed::Box::new(crate::future::TaskCompletionFuture::owned_by(
            crate::task::TaskHandle::new(0, 0),
        ));
        let fh = s.future_registry.borrow_mut().register(future, FutureOwner::Kernel);
        assert!(fh.is_some());
    }
}
