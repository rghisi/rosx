use crate::platform::cpu::Cpu;
use crate::kernel_cell::KernelCell;
use crate::kernel_services::services;
use crate::ports::driven::ForRequestingResched;
use crate::task::TaskHandle;
use crate::task::TaskState::Blocked;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum ExecutionContext {
    Kernel,
    UserTask,
}

pub(crate) struct ReschedFlag {
    pending: KernelCell<bool>,
}

impl ReschedFlag {
    pub(crate) const fn new() -> Self {
        ReschedFlag { pending: KernelCell::new(false) }
    }

    pub(crate) fn peek(&self) -> bool {
        *self.pending.borrow()
    }

    pub(crate) fn clear(&self) {
        *self.pending.borrow_mut() = false;
    }
}

impl ForRequestingResched for ReschedFlag {
    fn request_resched(&self) {
        *self.pending.borrow_mut() = true;
    }
}

pub struct ExecutionState<C: Cpu + 'static> {
    pub(crate) scheduler: TaskHandle,
    pub(crate) current_task: Option<TaskHandle>,
    preemption_enabled: bool,
    pub(crate) resched: &'static ReschedFlag,
    pub(crate) execution_context: ExecutionContext,
    pub(crate) cpu: &'static C,
}

impl<C: Cpu + 'static> ExecutionState<C> {
    pub(crate) fn new(scheduler: TaskHandle, cpu: &'static C) -> Self {
        ExecutionState {
            scheduler,
            current_task: None,
            preemption_enabled: false,
            resched: services().resched,
            execution_context: ExecutionContext::Kernel,
            cpu,
        }
    }

    #[inline(always)]
    pub(crate) fn preemption_allowed(&self) -> bool {
        self.preemption_enabled
    }

    #[inline(always)]
    pub(crate) fn allow_preemption(&mut self) {
        self.preemption_enabled = true;
    }

    #[inline(always)]
    pub(crate) fn forbid_preemption(&mut self) {
        self.preemption_enabled = false;
    }

    #[inline(always)]
    pub(crate) fn switch_to_task(&mut self, task_handle: TaskHandle) -> TaskHandle {
        let task_stack_pointer = services()
            .task_manager
            .borrow()
            .get_task_stack_pointer(task_handle);
        self.current_task = Some(task_handle);
        let scheduler_stack_pointer_pointer = services()
            .task_manager
            .borrow_mut()
            .get_task_stack_pointer_ref(self.scheduler);
        self.execution_context = ExecutionContext::UserTask;
        self.allow_preemption();
        let state_pointer = self as *mut ExecutionState<C> as *mut usize;
        self.cpu.swap_context(state_pointer, scheduler_stack_pointer_pointer, task_stack_pointer);
        self.forbid_preemption();
        self.execution_context = ExecutionContext::Kernel;

        self.current_task.take().unwrap()
    }

    #[inline(always)]
    pub(crate) fn switch_to_scheduler(&mut self) {
        if let Some(task_handle) = self.current_task.take() {
            let task_stack_pointer_reference = services()
                .task_manager
                .borrow_mut()
                .get_task_stack_pointer_ref(task_handle);
            self.forbid_preemption();
            self.execution_context = ExecutionContext::Kernel;
            self.current_task = Some(task_handle);
            let scheduler_stack_pointer = services().task_manager
                .borrow()
                .get_task_stack_pointer(self.scheduler);
            let state_pointer = self as *mut ExecutionState<C> as *mut usize;
            self.cpu.swap_context(state_pointer, task_stack_pointer_reference, scheduler_stack_pointer);
            self.execution_context = ExecutionContext::UserTask;
            self.allow_preemption();
        }
    }

    pub(crate) fn block_current_task(&mut self) {
        if let Some(task_handle) = self.current_task {
            services().task_manager
                .borrow_mut()
                .set_state(task_handle, Blocked);
        }
    }

    pub(crate) fn current_task(&self) -> TaskHandle {
        self.current_task.unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_makes_the_flag_pending_and_clear_drops_it() {
        let flag = ReschedFlag::new();
        assert!(!flag.peek());
        flag.request_resched();
        assert!(flag.peek());
        flag.clear();
        assert!(!flag.peek());
    }

    #[test]
    fn peek_does_not_clear_the_flag() {
        let flag = ReschedFlag::new();
        flag.request_resched();
        assert!(flag.peek());
        assert!(flag.peek());
    }
}
