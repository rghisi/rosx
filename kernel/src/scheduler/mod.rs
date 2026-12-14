pub mod algorithm;
pub mod fifo_strategy;
pub mod mlfq_strategy;
mod scheduler;
pub mod timer;

use crate::kernel_cell::KernelCell;
use crate::platform::platform::Platform;
use core::ptr::null_mut;

pub use algorithm::SchedulingAlgorithm;
pub use scheduler::Scheduler;
pub use scheduler::SchedulerWiring;
pub use timer::TimerManager;

pub(crate) type ActiveScheduler<P> = Scheduler<mlfq_strategy::MlfqStrategy, crate::kernel_ports::ProductionWiring<P>>;

static ACTIVE_SCHEDULER_SLOT: KernelCell<*mut ()> = KernelCell::new(null_mut());

pub(crate) fn install_active_scheduler<P: Platform + 'static>(cell: &'static KernelCell<ActiveScheduler<P>>) {
    *ACTIVE_SCHEDULER_SLOT.borrow_mut() =
        cell as *const KernelCell<ActiveScheduler<P>> as *mut KernelCell<ActiveScheduler<P>> as *mut ();
}

/// The one live production scheduler, typed by the caller's turbofish over the erased slot —
/// a static naming `P` is impossible (E0401) and would be shared across monomorphizations.
/// Invariant: exactly one live `ActiveScheduler<P>` per boot; `init::<P>()` installs it before
/// the first `Kernel<P>` exists. Rationale and evidence: docs/rationale/erased-scheduler-cell.md.
pub(crate) fn active_scheduler<P: Platform + 'static>() -> &'static KernelCell<ActiveScheduler<P>> {
    unsafe { &*(*ACTIVE_SCHEDULER_SLOT.borrow() as *mut KernelCell<ActiveScheduler<P>>) }
}

impl<P: Platform + 'static> ActiveScheduler<P> {
    pub fn run() {
        loop {
            active_scheduler::<P>().borrow_mut().step();
        }
    }
}

#[cfg(test)]
mod wire {
    use crate::kernel_ports::ProductionWiring;
    use crate::kernel_services::init;
    use crate::platform::dyn_platform::DynPlatform;
    use crate::scheduler::Scheduler;
    use crate::scheduler::active_scheduler;
    use crate::scheduler::mlfq_strategy::MlfqStrategy;

    pub(crate) fn wire() {
        init::<DynPlatform>();
        active_scheduler::<DynPlatform>().replace(Scheduler::new(MlfqStrategy::new(), ProductionWiring::<DynPlatform>::new()));
    }
}

#[cfg(test)]
pub(crate) use wire::wire as wire_scheduler_for_tests;

#[cfg(test)]
mod tests {
    use super::{Scheduler, SchedulerWiring};
    use crate::handle::FutureHandle;
    use crate::kernel_services::{init, services};
    use crate::platform::dyn_platform::DynPlatform;
    use crate::ports::driven::{ForCompletingExpiredTimers, ForExpiringTimers, ForManagingTasks, ForReadingSystemTime, ForSwitchingTaskContext, SwitchOutcome};
    use crate::scheduler::fifo_strategy::FifoStrategy;
    use crate::scheduler::mlfq_strategy::MlfqStrategy;
    use crate::task::{Task, TaskHandle, TaskState};
    use std::sync::{Mutex, Once};

    static INIT: Once = Once::new();

    fn setup() {
        INIT.call_once(|| init::<DynPlatform>());
    }

    struct NoopContextSwitcher;
    impl ForSwitchingTaskContext for NoopContextSwitcher {
        fn switch_to_task(&self, handle: TaskHandle) -> SwitchOutcome { SwitchOutcome::Unchanged(handle) }
    }

    struct NoopTimerHandler;
    impl ForCompletingExpiredTimers for NoopTimerHandler {
        fn complete_timer_future(&self, _handle: FutureHandle) {}
    }

    struct NoopTimeSource;
    impl ForReadingSystemTime for NoopTimeSource {
        fn now(&self) -> u64 { 0 }
    }

    struct NoopTimerExpiry;
    impl ForExpiringTimers for NoopTimerExpiry {
        fn pop_expired(&self, _now: u64) -> Option<alloc::vec::Vec<FutureHandle>> { None }
    }

    struct ServiceTasks;
    impl ForManagingTasks for ServiceTasks {
        fn get_state(&self, handle: TaskHandle) -> TaskState {
            services().task_manager.borrow().get_state(handle)
        }
        fn set_state(&self, handle: TaskHandle, state: TaskState) {
            services().task_manager.borrow_mut().set_state(handle, state)
        }
        fn remove_task(&self, handle: TaskHandle) {
            services().task_manager.borrow_mut().remove_task(handle)
        }
    }

    struct TestWiring;
    impl SchedulerWiring for TestWiring {
        type ContextSwitcher = NoopContextSwitcher;
        type TimerHandler = NoopTimerHandler;
        type TimeSource = NoopTimeSource;
        type TimerExpiry = NoopTimerExpiry;
        type Tasks = ServiceTasks;

        fn context_switcher(&self) -> &Self::ContextSwitcher { &NoopContextSwitcher }
        fn timer_handler(&self) -> &Self::TimerHandler { &NoopTimerHandler }
        fn time_source(&self) -> &Self::TimeSource { &NoopTimeSource }
        fn timer_expiry(&self) -> &Self::TimerExpiry { &NoopTimerExpiry }
        fn tasks(&self) -> &Self::Tasks { &ServiceTasks }
    }

    #[test]
    fn fifo_strategy_produces_functional_scheduler() {
        setup();
        let mut scheduler = Scheduler::new(FifoStrategy::new(), TestWiring);

        let task = Task::new("T", 0x1000, 0);
        let handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        services().task_manager.borrow_mut().set_state(handle, TaskState::Blocked);

        scheduler.wake_tasks(alloc::vec![handle]);
        assert_eq!(services().task_manager.borrow().get_state(handle), TaskState::Ready);
    }

    #[test]
    fn mlfq_strategy_produces_functional_scheduler() {
        setup();
        let mut scheduler = Scheduler::new(MlfqStrategy::new(), TestWiring);

        let task = Task::new("T", 0x1000, 0);
        let handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        services().task_manager.borrow_mut().set_state(handle, TaskState::Blocked);

        scheduler.wake_tasks(alloc::vec![handle]);
        assert_eq!(services().task_manager.borrow().get_state(handle), TaskState::Ready);
    }

    #[test]
    fn services_expose_timer_handler() {
        setup();
        let handler = services().timer_handler;
        let _ = &*handler;
    }

    struct RecordingContextSwitcher {
        calls: Mutex<Vec<TaskHandle>>,
    }
    impl ForSwitchingTaskContext for RecordingContextSwitcher {
        fn switch_to_task(&self, handle: TaskHandle) -> SwitchOutcome {
            self.calls.lock().unwrap().push(handle);
            SwitchOutcome::Unchanged(handle)
        }
    }

    struct RecordingTimerHandler {
        calls: Mutex<Vec<FutureHandle>>,
    }
    impl ForCompletingExpiredTimers for RecordingTimerHandler {
        fn complete_timer_future(&self, handle: FutureHandle) {
            self.calls.lock().unwrap().push(handle);
        }
    }

    struct RecordingTimeSource {
        now: u64,
        calls: Mutex<usize>,
    }
    impl ForReadingSystemTime for RecordingTimeSource {
        fn now(&self) -> u64 {
            *self.calls.lock().unwrap() += 1;
            self.now
        }
    }

    struct RecordingExpiry {
        seen_now: Mutex<Vec<u64>>,
    }
    impl ForExpiringTimers for RecordingExpiry {
        fn pop_expired(&self, now: u64) -> Option<alloc::vec::Vec<FutureHandle>> {
            self.seen_now.lock().unwrap().push(now);
            None
        }
    }

    struct RecordingTasks {
        calls: Mutex<Vec<(TaskHandle, TaskState)>>,
        states: Mutex<std::collections::BTreeMap<TaskHandle, TaskState>>,
    }
    impl RecordingTasks {
        fn seed(&self, handle: TaskHandle, state: TaskState) {
            self.states.lock().unwrap().insert(handle, state);
        }
    }
    impl ForManagingTasks for RecordingTasks {
        fn get_state(&self, handle: TaskHandle) -> TaskState {
            *self.states.lock().unwrap().get(&handle).unwrap_or(&TaskState::Created)
        }
        fn set_state(&self, handle: TaskHandle, state: TaskState) {
            self.calls.lock().unwrap().push((handle, state));
            self.states.lock().unwrap().insert(handle, state);
        }
        fn remove_task(&self, handle: TaskHandle) {
            self.calls.lock().unwrap().push((handle, TaskState::Terminated));
            self.states.lock().unwrap().insert(handle, TaskState::Terminated);
        }
    }

    struct RecordingWiring {
        context_switcher: &'static RecordingContextSwitcher,
        timer_handler: &'static RecordingTimerHandler,
        time_source: &'static RecordingTimeSource,
        timer_expiry: &'static RecordingExpiry,
        tasks: &'static RecordingTasks,
    }
    impl SchedulerWiring for RecordingWiring {
        type ContextSwitcher = RecordingContextSwitcher;
        type TimerHandler = RecordingTimerHandler;
        type TimeSource = RecordingTimeSource;
        type TimerExpiry = RecordingExpiry;
        type Tasks = RecordingTasks;

        fn context_switcher(&self) -> &Self::ContextSwitcher { self.context_switcher }
        fn timer_handler(&self) -> &Self::TimerHandler { self.timer_handler }
        fn time_source(&self) -> &Self::TimeSource { self.time_source }
        fn timer_expiry(&self) -> &Self::TimerExpiry { self.timer_expiry }
        fn tasks(&self) -> &Self::Tasks { self.tasks }
    }

    #[test]
    fn the_wiring_runs_the_scheduler_against_exactly_the_ports_it_holds() {
        setup();
        let idle = TaskHandle::new(9, 0);
        let ctx = Box::leak(Box::new(RecordingContextSwitcher { calls: Mutex::new(Vec::new()) }));
        let timer = Box::leak(Box::new(RecordingTimerHandler { calls: Mutex::new(Vec::new()) }));
        let time = Box::leak(Box::new(RecordingTimeSource { now: 4242, calls: Mutex::new(0) }));
        let expiry = Box::leak(Box::new(RecordingExpiry { seen_now: Mutex::new(Vec::new()) }));
        let tasks = Box::leak(Box::new(RecordingTasks { calls: Mutex::new(Vec::new()), states: Mutex::new(std::collections::BTreeMap::new()) }));
        tasks.seed(idle, TaskState::Running);

        let mut scheduler = Scheduler::new(MlfqStrategy::new(), RecordingWiring {
            context_switcher: ctx,
            timer_handler: timer,
            time_source: time,
            timer_expiry: expiry,
            tasks,
        });
        scheduler.set_idle_task(idle).unwrap();
        scheduler.step();

        assert_eq!(*time.calls.lock().unwrap(), 1);
        assert_eq!(*expiry.seen_now.lock().unwrap(), vec![4242]);
        assert!(timer.calls.lock().unwrap().is_empty());
        assert_eq!(*tasks.calls.lock().unwrap(), vec![(idle, TaskState::Running)]);
        assert_eq!(*ctx.calls.lock().unwrap(), vec![idle]);
    }
}