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

    pub(crate) fn take(&self) -> bool {
        let pending = *self.pending.borrow();
        *self.pending.borrow_mut() = false;
        pending
    }

    pub(crate) fn reset(&self) {
        *self.pending.borrow_mut() = false;
    }
}

impl ForRequestingResched for ReschedFlag {
    fn request_resched(&self) {
        *self.pending.borrow_mut() = true;
    }
}

pub struct ExecutionState {
    pub(crate) scheduler: TaskHandle,
    pub(crate) current_task: Option<TaskHandle>,
    pub(crate) preemption_enabled: bool,
    pub(crate) resched: &'static ReschedFlag,
    pub(crate) execution_context: ExecutionContext,
    pub(crate) cpu: &'static dyn Cpu,
}

impl ExecutionState {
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
        self.preemption_enabled = true;
        let state_pointer = self as *mut ExecutionState as *mut usize;
        self.cpu.swap_context(state_pointer, scheduler_stack_pointer_pointer, task_stack_pointer);
        self.preemption_enabled = false;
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
            self.preemption_enabled = false;
            self.execution_context = ExecutionContext::Kernel;
            self.current_task = Some(task_handle);
            let scheduler_stack_pointer = services().task_manager
                .borrow()
                .get_task_stack_pointer(self.scheduler);
            let state_pointer = self as *mut ExecutionState as *mut usize;
            self.cpu.swap_context(state_pointer, task_stack_pointer_reference, scheduler_stack_pointer);
            self.execution_context = ExecutionContext::UserTask;
            self.preemption_enabled = true;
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
    fn a_request_makes_the_flag_pending_and_take_consumes_it_once() {
        let flag = ReschedFlag::new();
        assert!(!flag.peek());
        flag.request_resched();
        assert!(flag.peek());
        assert!(flag.take());
        assert!(!flag.peek());
        assert!(!flag.take());
    }

    #[test]
    fn peek_does_not_clear_and_reset_drops_a_pending_request() {
        let flag = ReschedFlag::new();
        flag.request_resched();
        assert!(flag.peek());
        assert!(flag.peek());
        flag.reset();
        assert!(!flag.peek());
    }
}
