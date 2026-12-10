use crate::handle::FutureHandle;
use crate::kernel::kernel;
use crate::kernel_services::services;
use crate::ports::driven::ForCompletingExpiredTimers;
use crate::ports::driven::ForExpiringTimers;
use crate::ports::driven::ForManagingTasks;
use crate::ports::driven::ForReadingSystemTime;
use crate::ports::driven::ForSwitchingTaskContext;
use crate::ports::driven::SwitchOutcome;
use crate::scheduler::SchedulerWiring;
use crate::task::{TaskHandle, TaskState, YieldReason};

pub(crate) struct KernelContextSwitcher;
pub(crate) static KERNEL_CONTEXT_SWITCHER: KernelContextSwitcher = KernelContextSwitcher;

impl ForSwitchingTaskContext for KernelContextSwitcher {
    fn switch_to_task(&self, handle: TaskHandle) -> SwitchOutcome {
        let returned = kernel::<()>().execution_state.switch_to_task(handle);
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
pub(crate) static KERNEL_TIME_SOURCE: KernelTimeSource = KernelTimeSource;

impl ForReadingSystemTime for KernelTimeSource {
    fn now(&self) -> u64 {
        kernel::<()>().get_system_time()
    }
}

pub(crate) struct KernelTimerExpiry;
pub(crate) static KERNEL_TIMER_EXPIRY: KernelTimerExpiry = KernelTimerExpiry;

impl ForExpiringTimers for KernelTimerExpiry {
    fn pop_expired(&self, now: u64) -> Option<alloc::vec::Vec<FutureHandle>> {
        services().timer_manager.borrow_mut().pop_expired(now)
    }
}

pub(crate) struct KernelTaskManager;
pub(crate) static KERNEL_TASK_MANAGER: KernelTaskManager = KernelTaskManager;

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

pub(crate) struct KernelTimerCompletion;
pub(crate) static KERNEL_TIMER_COMPLETION: KernelTimerCompletion = KernelTimerCompletion;

impl ForCompletingExpiredTimers for KernelTimerCompletion {
    fn complete_timer_future(&self, handle: FutureHandle) {
        services().future_registry.borrow_mut().complete(handle);
    }
}

pub(crate) struct ProductionWiring;

impl SchedulerWiring for ProductionWiring {
    type ContextSwitcher = KernelContextSwitcher;
    type TimerHandler = KernelTimerCompletion;
    type TimeSource = KernelTimeSource;
    type TimerExpiry = KernelTimerExpiry;
    type Tasks = KernelTaskManager;

    fn context_switcher(&self) -> &Self::ContextSwitcher { &KERNEL_CONTEXT_SWITCHER }
    fn timer_handler(&self) -> &Self::TimerHandler { &KERNEL_TIMER_COMPLETION }
    fn time_source(&self) -> &Self::TimeSource { &KERNEL_TIME_SOURCE }
    fn timer_expiry(&self) -> &Self::TimerExpiry { &KERNEL_TIMER_EXPIRY }
    fn tasks(&self) -> &Self::Tasks { &KERNEL_TASK_MANAGER }
}