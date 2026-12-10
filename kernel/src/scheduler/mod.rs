pub mod algorithm;
pub mod fifo_strategy;
pub mod mlfq_strategy;
mod scheduler;
pub mod timer;

use crate::kernel_cell::KernelCell;
use crate::platform::platform::Platform;
use alloc::boxed::Box;

pub use algorithm::SchedulingAlgorithm;
pub use scheduler::Scheduler;
pub use scheduler::SchedulerWiring;
pub use timer::TimerManager;

pub(crate) type ActiveScheduler<P> =
    scheduler::Scheduler<<P as Platform>::Algorithm, crate::kernel_ports::ProductionWiring<P>>;

static SCHED_CTX: KernelCell<*mut ()> = KernelCell::new(core::ptr::null_mut());

/// The scheduler cell behind one erased pointer, created on first use for
/// the single `P` a kernel binary or the unit-test binary instantiates;
/// callers name the same `P` they name for the kernel context.
/// Rationale: docs/rationale/erased-kernel-context.md
pub(crate) fn scheduler<P: Platform>() -> &'static KernelCell<ActiveScheduler<P>> {
    if (*SCHED_CTX.borrow()).is_null() {
        let cell: &'static KernelCell<ActiveScheduler<P>> = Box::leak(Box::new(KernelCell::new(
            Scheduler::new(
                P::Algorithm::default(),
                crate::kernel_ports::ProductionWiring::new(),
            ),
        )));
        *SCHED_CTX.borrow_mut() = cell as *const KernelCell<ActiveScheduler<P>> as *mut ();
    }
    unsafe { &*(*SCHED_CTX.borrow() as *const KernelCell<ActiveScheduler<P>>) }
}

impl<P: Platform> ActiveScheduler<P> {
    pub fn run() {
        let cell = scheduler::<P>();
        loop {
            cell.borrow_mut().step();
        }
    }
}

#[cfg(test)]
pub(crate) fn wire_scheduler_for_tests() {
    scheduler::<crate::kernel::tests::TestPlatform>().replace(Scheduler::new(
        mlfq_strategy::MlfqStrategy::new(),
        crate::kernel_ports::ProductionWiring::new(),
    ));
}

#[cfg(test)]
mod tests {
    use super::{Scheduler, SchedulerWiring, SchedulingAlgorithm};
    use crate::handle::FutureHandle;
    use crate::kernel_services::{init, services};
    use crate::kernel_ports::ProductionWiring;
    use crate::ports::driven::{ForCompletingExpiredTimers, ForExpiringTimers, ForManagingTasks, ForReadingSystemTime, ForSwitchingTaskContext, SwitchOutcome};
    use crate::task::{Task, TaskHandle, TaskState};
    use std::sync::{Mutex, Once};

    static INIT: Once = Once::new();

    fn setup() {
        INIT.call_once(|| init());
    }

    fn wake_a_blocked_task<A: SchedulingAlgorithm>(
        mut scheduler: Scheduler<A, ProductionWiring<crate::kernel::tests::TestPlatform>>,
    ) {
        let task = Task::new("T", 0x1000, 0);
        let handle = services().task_manager.borrow_mut().add_task(task).unwrap();
        services().task_manager.borrow_mut().set_state(handle, TaskState::Blocked);

        scheduler.wake_tasks(alloc::vec![handle]);
        assert_eq!(services().task_manager.borrow().get_state(handle), TaskState::Ready);
    }

    #[test]
    fn a_fifo_scheduler_over_the_production_wiring_wakes_blocked_tasks() {
        setup();
        wake_a_blocked_task(Scheduler::new(super::fifo_strategy::FifoStrategy::new(), ProductionWiring::new()));
    }

    #[test]
    fn an_mlfq_scheduler_over_the_production_wiring_wakes_blocked_tasks() {
        setup();
        wake_a_blocked_task(Scheduler::new(super::mlfq_strategy::MlfqStrategy::new(), ProductionWiring::new()));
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

    struct GivenWiring {
        ctx: &'static RecordingContextSwitcher,
        timer: &'static RecordingTimerHandler,
        time: &'static RecordingTimeSource,
        expiry: &'static RecordingExpiry,
        tasks: &'static RecordingTasks,
    }

    impl SchedulerWiring for GivenWiring {
        type ContextSwitcher = RecordingContextSwitcher;
        type TimerHandler = RecordingTimerHandler;
        type TimeSource = RecordingTimeSource;
        type TimerExpiry = RecordingExpiry;
        type Tasks = RecordingTasks;

        fn context_switcher(&self) -> &Self::ContextSwitcher { self.ctx }
        fn timer_handler(&self) -> &Self::TimerHandler { self.timer }
        fn time_source(&self) -> &Self::TimeSource { self.time }
        fn timer_expiry(&self) -> &Self::TimerExpiry { self.expiry }
        fn tasks(&self) -> &Self::Tasks { self.tasks }
    }

    #[test]
    fn the_scheduler_runs_against_exactly_the_wiring_it_receives() {
        setup();
        let idle = TaskHandle::new(9, 0);
        let ctx = Box::leak(Box::new(RecordingContextSwitcher { calls: Mutex::new(Vec::new()) }));
        let timer = Box::leak(Box::new(RecordingTimerHandler { calls: Mutex::new(Vec::new()) }));
        let time = Box::leak(Box::new(RecordingTimeSource { now: 4242, calls: Mutex::new(0) }));
        let expiry = Box::leak(Box::new(RecordingExpiry { seen_now: Mutex::new(Vec::new()) }));
        let tasks = Box::leak(Box::new(RecordingTasks { calls: Mutex::new(Vec::new()), states: Mutex::new(std::collections::BTreeMap::new()) }));
        tasks.seed(idle, TaskState::Running);

        let mut scheduler = Scheduler::new(
            super::mlfq_strategy::MlfqStrategy::new(),
            GivenWiring { ctx, timer, time, expiry, tasks },
        );
        scheduler.set_idle_task(idle).unwrap();
        scheduler.step();

        assert_eq!(*time.calls.lock().unwrap(), 1);
        assert_eq!(*expiry.seen_now.lock().unwrap(), vec![4242]);
        assert!(timer.calls.lock().unwrap().is_empty());
        assert_eq!(*tasks.calls.lock().unwrap(), vec![(idle, TaskState::Running)]);
        assert_eq!(*ctx.calls.lock().unwrap(), vec![idle]);
    }
}