use crate::handle::FutureHandle;
use crate::kernel::kernel;
use crate::kernel_services::services;
use crate::platform::dyn_platform::DynPlatform;
use crate::ports::driven::ForCompletingExpiredTimers;
use crate::ports::driven::ForExpiringTimers;
use crate::ports::driven::ForManagingTasks;
use crate::ports::driven::ForReadingSystemTime;
use crate::ports::driven::ForSwitchingTaskContext;
use crate::ports::driven::SwitchOutcome;
use crate::scheduler::SchedulerWiring;
use crate::task::{TaskHandle, TaskState, YieldReason};

pub(crate) struct KernelContextSwitcher;

impl ForSwitchingTaskContext for KernelContextSwitcher {
    fn switch_to_task(&self, handle: TaskHandle) -> SwitchOutcome {
        let returned = kernel::<DynPlatform>().execution_state.switch_to_task(handle);
        services()
            .task_manager
            .borrow_mut()
            .observe_task_stack(returned);
        match services().task_manager.borrow().get_state(returned) {
            TaskState::Running => {
                let reason = services().task_manager.borrow().get_yield_reason(returned).unwrap_or(YieldReason::Voluntary);
                SwitchOutcome::Yielded(returned, reason)
            }
            TaskState::Blocked => SwitchOutcome::Blocked(returned),
            TaskState::Terminated => SwitchOutcome::Terminated(returned),
            _ => SwitchOutcome::Unchanged(returned),
        }
    }
}

pub(crate) struct KernelTimeSource;

impl ForReadingSystemTime for KernelTimeSource {
    fn now(&self) -> u64 {
        kernel::<DynPlatform>().get_system_time()
    }
}

pub(crate) struct KernelTimerExpiry;

impl ForExpiringTimers for KernelTimerExpiry {
    fn pop_expired(&self, now: u64) -> Option<alloc::vec::Vec<FutureHandle>> {
        services().timer_manager.borrow_mut().pop_expired(now)
    }
}

pub(crate) struct KernelTaskManager;

pub(crate) struct KernelTimerCompletion;

impl ForCompletingExpiredTimers for KernelTimerCompletion {
    fn complete_timer_future(&self, handle: FutureHandle) {
        services().timer_handler.complete_timer_future(handle);
    }
}

pub(crate) struct ProductionWiring {
    context_switcher: KernelContextSwitcher,
    timer_handler: KernelTimerCompletion,
    time_source: KernelTimeSource,
    timer_expiry: KernelTimerExpiry,
    tasks: KernelTaskManager,
}

impl ProductionWiring {
    pub(crate) const fn new() -> Self {
        ProductionWiring {
            context_switcher: KernelContextSwitcher,
            timer_handler: KernelTimerCompletion,
            time_source: KernelTimeSource,
            timer_expiry: KernelTimerExpiry,
            tasks: KernelTaskManager,
        }
    }
}

impl SchedulerWiring for ProductionWiring {
    type ContextSwitcher = KernelContextSwitcher;
    type TimerHandler = KernelTimerCompletion;
    type TimeSource = KernelTimeSource;
    type TimerExpiry = KernelTimerExpiry;
    type Tasks = KernelTaskManager;

    fn context_switcher(&self) -> &Self::ContextSwitcher { &self.context_switcher }
    fn timer_handler(&self) -> &Self::TimerHandler { &self.timer_handler }
    fn time_source(&self) -> &Self::TimeSource { &self.time_source }
    fn timer_expiry(&self) -> &Self::TimerExpiry { &self.timer_expiry }
    fn tasks(&self) -> &Self::Tasks { &self.tasks }
}

impl ForManagingTasks for KernelTaskManager {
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