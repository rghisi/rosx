use crate::platform::cpu::Cpu;
use crate::platform::elf::ElfArch;
#[cfg(not(test))]
use crate::platform::output::{KernelOutput, setup_default_output};
use crate::future::{CancelClass, FutureOwner, TaskCompletionFuture, TimeFuture};
use crate::future::waitset::WaitsetTake;
use system::waitset::WaitEvent;
use crate::kernel_services::services;
use crate::Platform;
use crate::scheduler::Scheduler;
#[cfg(not(test))]
use crate::kprintln;
use crate::io_authority::IoAuthority;
use crate::platform::portio::PortIo;

use crate::lifecycle::{KillError, TaskLifecycle};
use crate::ports::driven::ForRequestingResched;
use crate::state::ExecutionState;
use crate::task::{SharedTask, TaskFactory, TaskHandle, TaskName, YieldReason};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr::null_mut;
use crate::collections::arena::Error;
use crate::elf::ElfError;
use crate::future::Future;
use crate::handle::FutureHandle;
use crate::memory::memory_manager::MEMORY_MANAGER;
#[cfg(not(test))]
use crate::memory::MemoryBlocks;
use crate::platform::memory::MemoryModel;
use crate::kernel_cell::KernelCell;

static KERNEL_PTR: KernelCell<*mut Kernel> = KernelCell::new(null_mut());

pub fn kernel() -> &'static mut Kernel {
    unsafe { &mut **KERNEL_PTR.borrow() }
}

pub(crate) struct IoAccess {
    pub(crate) io: &'static IoAuthority,
    pub(crate) bus: &'static dyn PortIo,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum CancelError {
    Consumed,
    NotCancellable,
    AlreadyCompleted,
}

pub fn request_resched() {
    services().resched.request_resched();
}

pub struct Kernel {
    cpu: &'static dyn Cpu,
    pub(crate) task_factory: TaskFactory,
    pub(crate) ports: IoAccess,
    lifecycle: TaskLifecycle,
    pub(crate) execution_state: ExecutionState,
}

impl Kernel {
    pub fn new<P: Platform>() -> Self {
        let cpu: &'static dyn Cpu = Box::leak(Box::new(P::Cpu::default()));
        let elf_arch: &'static dyn ElfArch = Box::leak(Box::new(P::ElfArch::default()));
        let io_authority = Box::leak(Box::new(IoAuthority::new(P::IO_POOL)));
        let port_io: &'static dyn PortIo = Box::leak(Box::new(P::PortIo::default()));
        crate::kernel_services::init();
        let memory: &'static dyn MemoryModel = Box::leak(Box::new(P::Memory::new(&MEMORY_MANAGER)));
        crate::irq_guard::init_cpu(cpu);
        let task_factory = TaskFactory::new(memory, elf_arch);
        let scheduler_task =
            task_factory.task("[K] Main Thread", main_thread_run as *const () as usize, 0);
        let scheduler_task_handler = services()
            .task_manager
            .borrow_mut()
            .add_task(scheduler_task)
            .unwrap();
        services()
            .task_manager
            .borrow_mut()
            .borrow_task_mut(scheduler_task_handler)
            .unwrap()
            .prepare_entry(cpu);

        let ports = crate::scheduler::SchedulerPorts::new(
            &crate::kernel_ports::KERNEL_CONTEXT_SWITCHER,
            services().timer_handler,
            &crate::kernel_ports::KERNEL_TIME_SOURCE,
            &crate::kernel_ports::KERNEL_TIMER_EXPIRY,
            &crate::kernel_ports::KERNEL_TASK_MANAGER,
        );
        services().scheduler.replace(Scheduler::new(P::Algorithm::default(), ports));

        Kernel {
            cpu,
            task_factory,
            ports: IoAccess {
                io: io_authority,
                bus: port_io,
            },
            lifecycle: TaskLifecycle::production(io_authority, memory),
            execution_state: ExecutionState::new(scheduler_task_handler, cpu),
        }
    }

    pub fn setup(&mut self) {
        *KERNEL_PTR.borrow_mut() = self;
        self.execution_state.resched.clear();
        self.cpu.setup();
        let idle_task = self.task_factory.idle(self.cpu);
        let task_handle = services()
            .task_manager
            .borrow_mut()
            .add_task(idle_task)
            .unwrap();
        services()
            .task_manager
            .borrow_mut()
            .borrow_task_mut(task_handle)
            .unwrap()
            .prepare_entry(self.cpu);
        let _ = services().scheduler.borrow_mut().set_idle_task(task_handle);
    }

    pub fn start(&mut self) {
        let main_thread_handle = self.execution_state.scheduler;
        let scheduler_thread_stack_pointer = services()
            .task_manager
            .borrow()
            .get_task_stack_pointer(main_thread_handle);
        self.cpu.enable_interrupts();
        self.execution_state.forbid_preemption();
        let state_pointer = &mut self.execution_state as *mut ExecutionState as *mut usize;
        self.cpu
            .swap_context(state_pointer, null_mut(), scheduler_thread_stack_pointer);
    }

    pub fn schedule(
        &mut self,
        task: SharedTask,
        owner: FutureOwner,
    ) -> Result<FutureHandle, ()> {
        self.schedule_with_task_handle(task, owner).map(|(_task_handle, future_handle)| future_handle)
    }

    pub fn schedule_function(
        &mut self,
        name: &'static str,
        job: fn(),
        owner: FutureOwner,
    ) -> Result<FutureHandle, ()> {
        let task = self.task_factory.function(name, job);
        self.schedule(task, owner)
    }

    pub(crate) fn schedule_with_task_handle(
        &mut self,
        task: SharedTask,
        owner: FutureOwner,
    ) -> Result<(TaskHandle, FutureHandle), ()> {
        self.without_preemption(|kernel| {
            let result = services().task_manager.borrow_mut().add_task(task);
            match result {
                Ok(task_handle) => {
                    let future = Box::new(TaskCompletionFuture::owned_by(task_handle));
                    let future_handle = services().future_registry.borrow_mut().register(future, owner);
                    match future_handle {
                        Some(future_handle) => {
                            services().task_manager.borrow_mut().set_completion_future(task_handle, future_handle);
                            kernel.schedule_task(task_handle);
                            Ok((task_handle, future_handle))
                        }
                        None => {
                            services().task_manager.borrow_mut().remove_task(task_handle);
                            Err(())
                        }
                    }
                }
                Err(_) => Err(()),
            }
        })
    }

    pub fn load_elf_program(
        &mut self,
        name: &str,
        elf: &[u8],
        arguments_blob: Vec<u8>,
        owner: FutureOwner,
    ) -> Result<FutureHandle, ElfError> {
        let task = self.task_factory.elf(name, elf, arguments_blob)?;
        let group = task.group();
        match self.schedule_with_task_handle(task, owner) {
            Ok((_task_handle, future_handle)) => Ok(future_handle),
            Err(()) => {
                unsafe { self.task_factory.memory().destroy(group) };
                Err(ElfError::CannotBeScheduled)
            }
        }
    }

    pub fn timer_start(&mut self, millis: u64, owner: FutureOwner) -> Option<FutureHandle> {
        let task = self.execution_state.current_task();
        let future = Box::new(TimeFuture::owned_by(task));
        let handle = services().future_registry.borrow_mut().register(future, owner)?;
        services().timer_manager.borrow_mut().add_sleep(
            kernel().get_system_time(),
            millis,
            handle,
        );
        Some(handle)
    }

    pub(crate) fn cancel_future(&mut self, handle: FutureHandle) -> Result<(), CancelError> {
        self.without_preemption(|_kernel| {
            let class = {
                let registry = services().future_registry.borrow_mut();
                match registry.cancel_class(handle) {
                    None => return Err(CancelError::Consumed),
                    Some(CancelClass::Refused) => return Err(CancelError::NotCancellable),
                    Some(class) => class,
                }
            };
            if services().future_registry.borrow_mut().get(handle) == Some(true) {
                return Err(CancelError::AlreadyCompleted);
            }
            let futex_with_waiters = matches!(class, CancelClass::Futex) && {
                let registry = services().future_registry.borrow_mut();
                registry.has_waiter(handle) || registry.has_parents(handle)
            };
            match class {
                CancelClass::Timer => services().timer_manager.borrow_mut().discard_futures(&[handle]),
                CancelClass::Parked => services().ipc_manager.borrow_mut().discard_parked_futures(&[handle]),
                CancelClass::Futex => {}
                CancelClass::Refused => return Err(CancelError::NotCancellable),
            }
            let registry = services().future_registry.borrow_mut();
            if futex_with_waiters {
                registry.cancel_futex(handle);
            } else if registry.has_waiter(handle) {
                registry.cancel(handle);
            } else {
                let _ = registry.consume(handle);
            }
            Ok(())
        })
    }

    pub fn wait_future(&mut self, handle: FutureHandle) -> Result<Box<dyn Future + Send + Sync>, Error> {
        if !self.is_future_completed(handle) {
            let task_handle = self.execution_state.current_task();
            self.execution_state.block_current_task();
            services().future_registry.borrow_mut().register_waiter(handle, task_handle);
            self.execution_state.switch_to_scheduler();
        }
        services().future_registry.borrow_mut().consume(handle)
    }

    pub fn wait<T: Future + Send + Sync + 'static>(&mut self, handle: FutureHandle) -> Option<Box<T>> {
        self.wait_future(handle).ok()?.into_any().downcast::<T>().ok()
    }

    pub fn wait_waitset(&mut self, handle: FutureHandle) -> Result<WaitEvent, Error> {
        loop {
            match services().future_registry.borrow_mut().take_pending(handle) {
                WaitsetTake::Event(event) => return Ok(event),
                WaitsetTake::Empty => {
                    self.execution_state.block_current_task();
                    let task_handle = self.execution_state.current_task();
                    services().future_registry.borrow_mut().register_waiter(handle, task_handle);
                    self.execution_state.switch_to_scheduler();
                }
                WaitsetTake::Gone => return Err(Error::NotFound),
            }
        }
    }

    pub fn is_future_completed(&self, handle: FutureHandle) -> bool {
        services().future_registry.borrow_mut().get(handle).unwrap_or(true)
    }

    pub fn task_yield(&mut self) {
        if let Some(task_handle) = self.execution_state.current_task {
            services().task_manager.borrow_mut().set_yield_reason(task_handle, YieldReason::Voluntary);
        }
        self.execution_state.switch_to_scheduler();
    }

    pub fn maybe_resched(&mut self) {
        if !self.execution_state.resched.peek() {
            return;
        }
        if !self.execution_state.preemption_allowed() {
            return;
        }
        self.execution_state.resched.clear();
        if services().scheduler.borrow_mut().should_preempt() {
            if let Some(task_handle) = self.execution_state.current_task {
                services().task_manager.borrow_mut().set_yield_reason(task_handle, YieldReason::Preempted);
            }
            self.execution_state.switch_to_scheduler();
        }
    }

    pub fn switch_to_task(&mut self, task_handle: TaskHandle) -> TaskHandle {
        self.execution_state.switch_to_task(task_handle)
    }

    pub(crate) fn terminate_and_yield(&mut self) -> ! {
        self.terminate_with_status(system::exit::encode(system::exit::EXIT_REASON_CLEAN, 0))
    }

    pub(crate) fn terminate_with_status(&mut self, status: i32) -> ! {
        self.execution_state.forbid_preemption();
        if let Some(task_handle) = self.execution_state.current_task.take() {
            self.lifecycle.terminate(task_handle, status);
            self.execution_state.current_task = Some(task_handle);
        }
        self.execution_state.switch_to_scheduler();
        unreachable!()
    }

    pub fn end_faulting_program(&mut self, status: i32) -> ! {
        self.execution_state.forbid_preemption();
        if let Some(task_handle) = self.execution_state.current_task.take() {
            self.lifecycle.terminate_group(task_handle, status);
            self.execution_state.current_task = Some(task_handle);
        }
        self.execution_state.switch_to_scheduler();
        unreachable!()
    }

    pub(crate) fn kill_task(&mut self, completion: FutureHandle) -> Result<(), KillError> {
        self.without_preemption(|kernel| {
            kernel.lifecycle.kill(completion, kernel.execution_state.current_task)
        })
    }

    #[inline]
    fn without_preemption<R>(&mut self, run: impl FnOnce(&mut Kernel) -> R) -> R {
        let previous = self.execution_state.preemption_allowed();
        self.execution_state.forbid_preemption();
        let result = run(self);
        if previous {
            self.execution_state.allow_preemption();
        } else {
            self.execution_state.forbid_preemption();
        }
        result
    }

    pub fn current_task_is_user(&self) -> bool {
        match self.execution_state.current_task {
            Some(task) => services().task_manager.borrow().is_user(task),
            None => false,
        }
    }

    pub fn current_task_name(&self) -> TaskName {
        let Some(handle) = self.execution_state.current_task else {
            return TaskName::new("kernel");
        };
        services()
            .task_manager
            .borrow()
            .name_of(handle)
            .unwrap_or_else(|| TaskName::new("unknown"))
    }

    #[inline(always)]
    pub fn get_system_time(&self) -> u64 {
        self.cpu.get_system_time()
    }

    fn schedule_task(&mut self, task_handle: TaskHandle) {
        {
            let result = services().task_manager.borrow_mut().borrow_task_mut(task_handle);
            match result {
                Ok(task) => {
                    task.prepare_entry(self.cpu);
                }
                Err(_) => {
                    panic!("Not able to schedule task");
                }
            }
        }
        services().scheduler.borrow_mut().push_task(task_handle);
    }

}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::future::waitset::WaitsetFuture;
    use crate::future::FutureReport;
    use crate::platform::elf::ElfArch;
    use crate::platform::io::{IoRange, IoSpace};
    use crate::platform::memory::BlockStore;
    use crate::platform::portio::PortIo;
    use crate::state::ExecutionContext;
    use crate::task::Task;
    use system::error::ErrorCode;

    const STUB_IO_POOL: &[IoRange] = &[
        IoRange::new(IoSpace::Port, 0x620, 0x10),
        IoRange::new(IoSpace::Port, 0x630, 0x10),
    ];

    struct StubCpu;

    impl Cpu for StubCpu {
        fn setup(&self) {}
        fn enable_interrupts(&self) {}
        fn disable_interrupts(&self) {}
        fn are_interrupts_enabled(&self) -> bool {
            false
        }
        fn initialize_stack(&self, stack_pointer: usize, _entry_point: usize, _param1: usize, _param2: usize) -> usize {
            stack_pointer
        }
        fn swap_context(&self, _state: *mut usize, _stack_pointer_to_store: *mut usize, _stack_pointer_to_load: usize) {}
        fn get_system_time(&self) -> u64 {
            0
        }
        fn halt(&self) {}
    }

    struct StubElfArch;

    impl ElfArch for StubElfArch {
        fn apply_relocation(&self, _base: usize, _offset: usize, _info: u64, _addend: i64) {}
        fn image_loaded(&self, _base: usize, _len: usize) {}
    }

    struct StubPortIo;

    impl PortIo for StubPortIo {
        fn read(&self, _port: u16, _width: crate::platform::portio::PortWidth) -> u32 {
            0
        }
        fn write(&self, _port: u16, _value: u32, _width: crate::platform::portio::PortWidth) {}
        fn read_words(&self, _port: u16, _destination: &mut [u16]) {}
        fn write_words(&self, _port: u16, _source: &[u16]) {}
    }

    pub(crate) fn add_created_task(name: &'static str) -> TaskHandle {
        services().task_manager.borrow_mut().add_task(Task::new(name, 0x1000, 0)).unwrap()
    }

    pub(crate) fn test_memory() -> &'static dyn MemoryModel {
        Box::leak(Box::new(crate::memory::test_blocks::TestMemoryModel::new(
            &crate::memory::memory_manager::MEMORY_MANAGER,
        )))
    }

    pub(crate) fn stub_kernel(scheduler: TaskHandle, current_task: Option<TaskHandle>, preemption_enabled: bool) -> &'static mut Kernel {
        let cpu = Box::leak(Box::new(StubCpu)) as &'static dyn Cpu;
        let io_authority = Box::leak(Box::new(IoAuthority::new(STUB_IO_POOL)));
        let mut execution_state = ExecutionState::new(scheduler, cpu);
        execution_state.current_task = current_task;
        execution_state.execution_context = ExecutionContext::UserTask;
        if preemption_enabled {
            execution_state.allow_preemption();
        }
        let kernel: &'static mut Kernel = Box::leak(Box::new(Kernel {
            cpu,
            task_factory: TaskFactory::new(
                test_memory(),
                Box::leak(Box::new(StubElfArch)) as &'static dyn ElfArch,
            ),
            ports: IoAccess {
                io: io_authority,
                bus: Box::leak(Box::new(StubPortIo)) as &'static dyn PortIo,
            },
            lifecycle: TaskLifecycle::production(io_authority, test_memory()),
            execution_state,
        }));
        kernel
    }

    pub(crate) fn install_stub_kernel(scheduler: TaskHandle, current_task: Option<TaskHandle>, preemption_enabled: bool, need_resched: bool) {
        services().resched.clear();
        if need_resched {
            services().resched.request_resched();
        }
        let kernel = stub_kernel(scheduler, current_task, preemption_enabled);
        *KERNEL_PTR.borrow_mut() = kernel as *mut Kernel;
    }

    pub(crate) fn uninstall_stub_kernel() {
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    fn yield_reason_of(handle: TaskHandle) -> Option<YieldReason> {
        services().task_manager.borrow().get_yield_reason(handle)
    }

    struct NoPreemptAlgorithm;

    impl crate::scheduler::SchedulingAlgorithm for NoPreemptAlgorithm {
        fn pick_next(&mut self) -> Option<TaskHandle> { None }
        fn record_yield(&mut self, _handle: TaskHandle, _reason: YieldReason) {}
        fn requeue_after_run(&mut self, _handle: TaskHandle) {}
        fn push_ready(&mut self, _handle: TaskHandle) {}
        fn should_preempt(&mut self) -> bool { false }
        fn on_task_start(&mut self, _handle: TaskHandle) {}
    }

    fn install_never_preempting_scheduler() {
        services()
            .scheduler
            .replace(crate::scheduler::Scheduler::new(NoPreemptAlgorithm, crate::scheduler::SchedulerPorts::noop()));
    }

    #[test]
    fn consult_without_intent_is_inert() {
        crate::kernel_services::init();
        let scheduler = add_created_task("[T] consult-scheduler");
        let current = add_created_task("[T] consult-current");
        install_stub_kernel(scheduler, Some(current), true, false);
        kernel().maybe_resched();
        assert!(!kernel().execution_state.resched.peek());
        assert_eq!(yield_reason_of(current), None);
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn consult_with_intent_and_enabled_preemption_clears_intent_and_stamps_preemption() {
        crate::kernel_services::init();
        let scheduler = add_created_task("[T] fire-scheduler");
        let current = add_created_task("[T] fire-current");
        install_stub_kernel(scheduler, Some(current), true, true);
        kernel().maybe_resched();
        assert!(!kernel().execution_state.resched.peek());
        assert_eq!(yield_reason_of(current), Some(YieldReason::Preempted));
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn intent_survives_disabled_window_until_next_consult() {
        crate::kernel_services::init();
        let scheduler = add_created_task("[T] defer-scheduler");
        let current = add_created_task("[T] defer-current");
        install_stub_kernel(scheduler, Some(current), false, true);
        kernel().maybe_resched();
        assert!(kernel().execution_state.resched.peek());
        assert_eq!(yield_reason_of(current), None);
        kernel().execution_state.allow_preemption();
        kernel().maybe_resched();
        assert!(!kernel().execution_state.resched.peek());
        assert_eq!(yield_reason_of(current), Some(YieldReason::Preempted));
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn a_verdict_of_no_clears_the_intent_without_switching() {
        crate::kernel_services::init();
        let scheduler = add_created_task("[T] quiet-scheduler");
        let current = add_created_task("[T] quiet-current");
        install_stub_kernel(scheduler, Some(current), true, true);
        install_never_preempting_scheduler();
        kernel().maybe_resched();
        assert!(!kernel().execution_state.resched.peek());
        assert_eq!(yield_reason_of(current), None);
        crate::scheduler::wire_scheduler_for_tests();
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn without_preemption_runs_the_closure_disabled_and_restores_an_enabled_flag() {
        install_kill_stage();
        kernel().execution_state.allow_preemption();

        let (inside, result) = kernel().without_preemption(|kernel| {
            (kernel.execution_state.preemption_allowed(), "done")
        });

        assert!(!inside);
        assert_eq!(result, "done");
        assert!(kernel().execution_state.preemption_allowed());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn without_preemption_restores_a_disabled_flag() {
        install_kill_stage();
        assert!(!kernel().execution_state.preemption_allowed());

        kernel().without_preemption(|kernel| {
            assert!(!kernel.execution_state.preemption_allowed());
        });

        assert!(!kernel().execution_state.preemption_allowed());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn without_preemption_restores_false_when_the_closure_allows_preemption() {
        install_kill_stage();
        assert!(!kernel().execution_state.preemption_allowed());

        kernel().without_preemption(|kernel| {
            kernel.execution_state.allow_preemption();
            assert!(kernel.execution_state.preemption_allowed());
        });

        assert!(!kernel().execution_state.preemption_allowed());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn nested_without_preemption_restores_each_level() {
        install_kill_stage();
        kernel().execution_state.allow_preemption();

        kernel().without_preemption(|outer| {
            assert!(!outer.execution_state.preemption_allowed());
            outer.execution_state.allow_preemption();
            outer.without_preemption(|inner| {
                assert!(!inner.execution_state.preemption_allowed());
            });
            assert!(outer.execution_state.preemption_allowed());
        });

        assert!(kernel().execution_state.preemption_allowed());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_task_restores_preemption_when_it_was_enabled() {
        install_kill_stage();
        let (_victim, completion) = spawn_paired("[T] kill-restore-on");
        kernel().execution_state.allow_preemption();

        assert_eq!(kernel().kill_task(completion), Ok(()));

        assert!(kernel().execution_state.preemption_allowed());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_task_keeps_preemption_disabled_when_it_was_disabled() {
        install_kill_stage();
        let (_victim, completion) = spawn_paired("[T] kill-restore-off");
        assert!(!kernel().execution_state.preemption_allowed());

        assert_eq!(kernel().kill_task(completion), Ok(()));

        assert!(!kernel().execution_state.preemption_allowed());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn schedule_restores_preemption_when_it_was_enabled() {
        install_kill_stage();
        kernel().execution_state.allow_preemption();

        let (_task, _completion) = spawn_paired("[T] sched-restore-on");

        assert!(kernel().execution_state.preemption_allowed());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn schedule_keeps_preemption_disabled_when_it_was_disabled() {
        install_kill_stage();
        assert!(!kernel().execution_state.preemption_allowed());

        let (_task, _completion) = spawn_paired("[T] sched-restore-off");

        assert!(!kernel().execution_state.preemption_allowed());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn schedule_restores_preemption_when_the_registry_refuses() {
        install_kill_stage();
        kernel().execution_state.allow_preemption();
        let fillers = exhaust_future_registry();

        let task = Task::new("[T] sched-restore-refused", 0x1000, 0);
        assert_eq!(
            kernel().schedule_with_task_handle(task, FutureOwner::Kernel),
            Err(())
        );

        assert!(kernel().execution_state.preemption_allowed());
        release_future_registry(fillers);
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn request_resched_sets_the_intent_flag() {
        crate::kernel_services::init();
        let scheduler = add_created_task("[T] mark-scheduler");
        install_stub_kernel(scheduler, None, false, false);
        request_resched();
        assert!(kernel().execution_state.resched.peek());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn setup_clears_an_early_resched_request() {
        crate::kernel_services::init();
        crate::scheduler::wire_scheduler_for_tests();
        services().resched.request_resched();
        let scheduler = add_created_task("[T] setup-scheduler");
        let kernel = stub_kernel(scheduler, None, false);
        assert!(kernel.execution_state.resched.peek());

        kernel.setup();

        assert!(!kernel.execution_state.resched.peek());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn future_notify_wake_marks_resched_intent() {
        crate::kernel_services::init();
        let scheduler = add_created_task("[T] wake-scheduler");
        let sleeper = add_created_task("[T] wake-sleeper");
        install_stub_kernel(scheduler, Some(sleeper), true, false);
        let future = Box::new(TaskCompletionFuture::owned_by(sleeper));
        let future_handle = services().future_registry.borrow_mut().register(future, FutureOwner::Kernel).expect("register");
        services().future_registry.borrow_mut().register_waiter(future_handle, sleeper);
        services().future_registry.borrow_mut().notify(future_handle);
        assert!(kernel().execution_state.resched.peek());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    pub(crate) fn spawn_paired(name: &'static str) -> (TaskHandle, crate::handle::FutureHandle) {
        let task = Task::new(name, 0x1000, 0);
        kernel()
            .schedule_with_task_handle(task, FutureOwner::Kernel)
            .expect("schedule a paired task")
    }

    pub(crate) fn install_kill_stage() -> TaskHandle {
        crate::kernel_services::init();
        crate::scheduler::wire_scheduler_for_tests();
        let scheduler = add_created_task("[T] kill-scheduler");
        let killer = add_created_task("[T] kill-killer");
        install_stub_kernel(scheduler, Some(killer), false, false);
        killer
    }

    pub(crate) fn completion_status(handle: crate::handle::FutureHandle) -> i32 {
        let consumed = services()
            .future_registry
            .borrow_mut()
            .consume(handle)
            .expect("completion future stays consumable until taken");
        consumed
            .as_any()
            .downcast_ref::<TaskCompletionFuture>()
            .expect("task completion future")
            .status()
    }

    #[test]
    fn current_task_kind_distinguishes_user_entry_from_kernel_tasks() {
        install_kill_stage();
        let kernel_task = add_created_task("[T] kernel-kind");
        assert!(!kernel().current_task_is_user());
        let group = crate::task::GroupId::allocate();
        let user_task = services()
            .task_manager
            .borrow_mut()
            .add_task(crate::task::new_entrypoint_task(0x1000, group))
            .expect("add a user entry task");
        kernel().execution_state.current_task = Some(user_task);
        assert!(kernel().current_task_is_user());
        kernel().execution_state.current_task = Some(kernel_task);
        assert!(!kernel().current_task_is_user());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_ready_task_stamps_interrupted_and_clears_it_away() {
        install_kill_stage();
        let (victim, completion) = spawn_paired("[T] kill-victim");

        assert_eq!(kernel().kill_task(completion), Ok(()));

        assert_eq!(
            services().future_registry.borrow_mut().get(completion),
            Some(true)
        );
        assert_eq!(completion_status(completion), system::exit::interrupted_status());
        assert_eq!(
            services().task_manager.borrow().get_state(victim),
            crate::task::TaskState::Terminated
        );
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_wakes_a_parent_parked_on_the_completion_future() {
        let killer = install_kill_stage();
        let (_victim, completion) = spawn_paired("[T] kill-waited");
        services()
            .future_registry
            .borrow_mut()
            .register_waiter(completion, killer);

        assert_eq!(kernel().kill_task(completion), Ok(()));

        assert_eq!(
            services().task_manager.borrow().get_state(killer),
            crate::task::TaskState::Ready
        );
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_blocked_task_leaves_it_unresurrectable() {
        install_kill_stage();
        let (victim, completion) = spawn_paired("[T] kill-blocked");
        let gate = services()
            .future_registry
            .borrow_mut()
            .register(Box::new(TimeFuture::owned_by(crate::task::TaskHandle::new(u16::MAX, 0))), FutureOwner::Kernel)
            .expect("register gate future");
        services()
            .future_registry
            .borrow_mut()
            .register_waiter(gate, victim);
        services()
            .task_manager
            .borrow_mut()
            .set_state(victim, crate::task::TaskState::Blocked);

        assert_eq!(kernel().kill_task(completion), Ok(()));

        services().future_registry.borrow_mut().notify(gate);
        assert_eq!(
            services().task_manager.borrow().get_state(victim),
            crate::task::TaskState::Terminated
        );
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_after_death_reports_the_target_terminated() {
        install_kill_stage();
        let (_victim, completion) = spawn_paired("[T] kill-twice");

        assert_eq!(kernel().kill_task(completion), Ok(()));
        assert_eq!(
            kernel().kill_task(completion),
            Err(KillError::TargetTerminated)
        );
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_refuses_to_terminate_the_caller_itself() {
        install_kill_stage();
        let (self_handle, self_completion) = spawn_paired("[T] kill-self");
        kernel().execution_state.current_task = Some(self_handle);

        assert_eq!(
            kernel().kill_task(self_completion),
            Err(KillError::TargetRunning)
        );
        assert_ne!(
            services().task_manager.borrow().get_state(self_handle),
            crate::task::TaskState::Terminated
        );
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_refuses_handles_that_are_not_live_completion_futures() {
        install_kill_stage();
        let foreign = services()
            .future_registry
            .borrow_mut()
            .register(Box::new(TimeFuture::owned_by(crate::task::TaskHandle::new(u16::MAX, 0))), FutureOwner::Kernel)
            .expect("register foreign future");

        assert_eq!(
            kernel().kill_task(foreign),
            Err(KillError::TargetTerminated)
        );
        assert_eq!(
            kernel().kill_task(crate::handle::FutureHandle::new(1234, 9)),
            Err(KillError::TargetTerminated)
        );
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_surrenders_the_targets_io_grants() {
        install_kill_stage();
        let authority = kernel().ports.io;
        let (victim, completion) = spawn_paired("[T] kill-ports");
        authority
            .acquire(victim, 0x620, 0x10)
            .expect("victim acquires the range");

        assert_eq!(kernel().kill_task(completion), Ok(()));

        let heir = add_created_task("[T] kill-port-heir");
        assert!(authority.acquire(heir, 0x620, 0x10).is_ok());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_inside_one_program_ends_only_the_named_task() {
        let killer = install_kill_stage();
        let group = crate::task::GroupId::allocate();
        let (first, first_completion) = kernel()
            .schedule_with_task_handle(crate::task::new_entrypoint_task(0x1000, group), FutureOwner::Kernel)
            .expect("first group member");
        let (second, second_completion) = kernel()
            .schedule_with_task_handle(crate::task::new_entrypoint_task(0x1000, group), FutureOwner::Kernel)
            .expect("second group member");
        let (caller, caller_completion) = kernel()
            .schedule_with_task_handle(crate::task::new_entrypoint_task(0x1000, group), FutureOwner::Kernel)
            .expect("caller in the same group");
        kernel().execution_state.current_task = Some(caller);
        let layout = core::alloc::Layout::from_size_align(2048, 8).unwrap();
        let owned = services()
            .memory_manager
            .allocate(layout, crate::platform::memory::BlockTag::Group(group));
        assert!(owned.is_some());
        services()
            .ipc_manager
            .borrow_mut()
            .bind_service("kill/same-group", Some(group))
            .expect("bind under the shared group");

        assert_eq!(kernel().kill_task(first_completion), Ok(()));
        assert_eq!(
            services().task_manager.borrow().get_state(first),
            crate::task::TaskState::Terminated
        );
        assert_ne!(
            services().task_manager.borrow().get_state(second),
            crate::task::TaskState::Terminated,
            "the sibling remains live for a same-group caller"
        );
        assert_ne!(
            services().task_manager.borrow().get_state(caller),
            crate::task::TaskState::Terminated
        );
        assert_eq!(
            services()
                .ipc_manager
                .borrow_mut()
                .bind_service("kill/same-group", None),
            Err(crate::ipc::errors::IpcBindingError::AlreadyBound)
        );

        assert_eq!(kernel().kill_task(second_completion), Ok(()));
        assert_ne!(
            services().task_manager.borrow().get_state(caller),
            crate::task::TaskState::Terminated
        );
        assert_eq!(
            services()
                .ipc_manager
                .borrow_mut()
                .bind_service("kill/same-group", None),
            Err(crate::ipc::errors::IpcBindingError::AlreadyBound),
            "the caller keeps the group alive"
        );

        kernel().execution_state.current_task = Some(killer);
        assert_eq!(kernel().kill_task(caller_completion), Ok(()));
        assert!(
            services()
                .ipc_manager
                .borrow_mut()
                .bind_service("kill/same-group", None)
                .is_ok(),
            "the last cross-group kill releases the group's name"
        );
        assert_eq!(services().memory_manager.group_bytes(group), 0);
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_of_a_program_ends_every_live_group_member() {
        install_kill_stage();
        let group = crate::task::GroupId::allocate();
        let (first, first_completion) = kernel()
            .schedule_with_task_handle(crate::task::new_entrypoint_task(0x1000, group), FutureOwner::Kernel)
            .expect("first group member");
        let (second, second_completion) = kernel()
            .schedule_with_task_handle(crate::task::new_entrypoint_task(0x1000, group), FutureOwner::Kernel)
            .expect("second group member");
        let layout = core::alloc::Layout::from_size_align(2048, 8).unwrap();
        let owned = services()
            .memory_manager
            .allocate(layout, crate::platform::memory::BlockTag::Group(group));
        assert!(owned.is_some());
        services()
            .ipc_manager
            .borrow_mut()
            .bind_service("kill/whole-group", Some(group))
            .expect("bind under the shared group");

        assert_eq!(kernel().kill_task(first_completion), Ok(()));

        assert_eq!(
            services().task_manager.borrow().get_state(first),
            crate::task::TaskState::Terminated
        );
        assert_eq!(
            services().task_manager.borrow().get_state(second),
            crate::task::TaskState::Terminated,
            "the sibling is torn down with the target's program"
        );
        assert!(services().task_manager.borrow().group_members(group).is_empty());
        assert_eq!(services().memory_manager.group_bytes(group), 0);
        assert!(
            services()
                .ipc_manager
                .borrow_mut()
                .bind_service("kill/whole-group", None)
                .is_ok(),
            "the last member's teardown releases the group's name"
        );
        assert_eq!(completion_status(first_completion), system::exit::interrupted_status());
        assert_eq!(completion_status(second_completion), system::exit::interrupted_status());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_of_a_program_tears_down_a_sibling_blocked_on_the_main_completion() {
        install_kill_stage();
        let group = crate::task::GroupId::allocate();
        let (_leader, leader_completion) = kernel()
            .schedule_with_task_handle(crate::task::new_entrypoint_task(0x1000, group), FutureOwner::Kernel)
            .expect("main group member");
        let (sibling, sibling_completion) = kernel()
            .schedule_with_task_handle(crate::task::new_entrypoint_task(0x1000, group), FutureOwner::Kernel)
            .expect("sibling group member");
        services()
            .future_registry
            .borrow_mut()
            .register_waiter(leader_completion, sibling);
        services()
            .task_manager
            .borrow_mut()
            .set_state(sibling, crate::task::TaskState::Blocked);

        assert_eq!(kernel().kill_task(leader_completion), Ok(()));

        assert_eq!(
            services().task_manager.borrow().get_state(sibling),
            crate::task::TaskState::Terminated,
            "a wake cannot resurrect the killed sibling"
        );
        assert_eq!(completion_status(leader_completion), system::exit::interrupted_status());
        assert_eq!(completion_status(sibling_completion), system::exit::interrupted_status());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_of_a_program_tears_down_a_sibling_blocked_on_ipc() {
        install_kill_stage();
        services()
            .ipc_manager
            .borrow_mut()
            .bind_service("kill/group-ipc", None)
            .expect("bind the group IPC service");
        let group = crate::task::GroupId::allocate();
        let (_leader, leader_completion) = kernel()
            .schedule_with_task_handle(crate::task::new_entrypoint_task(0x1000, group), FutureOwner::Kernel)
            .expect("main group member");
        let (sibling, _sibling_completion) = kernel()
            .schedule_with_task_handle(crate::task::new_entrypoint_task(0x1000, group), FutureOwner::Kernel)
            .expect("sibling group member");
        let connection = services()
            .ipc_manager
            .borrow_mut()
            .connect("kill/group-ipc", sibling)
            .expect("sibling connects");
        let parked = services()
            .ipc_manager
            .borrow_mut()
            .receive_message_async(connection, FutureOwner::Kernel, sibling)
            .unwrap();
        let server = add_created_task("[T] kill-group-ipc-server");
        services()
            .task_manager
            .borrow_mut()
            .set_state(sibling, crate::task::TaskState::Blocked);

        assert_eq!(kernel().kill_task(leader_completion), Ok(()));

        assert_eq!(
            services().task_manager.borrow().get_state(sibling),
            crate::task::TaskState::Terminated
        );
        assert_eq!(services().future_registry.borrow_mut().get(parked), None);
        assert_eq!(
            services().ipc_manager.borrow_mut().send_message(
                server,
                &system::ipc::Message::new(
                    connection.pack() as u32,
                    &[0u8; system::ipc::MESSAGE_PAYLOAD_BYTES]
                )
            ),
            Err(crate::ipc::errors::IpcSendError::ConnectionNotFound)
        );
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_of_a_program_spares_a_background_pipeline_stage() {
        install_kill_stage();
        let group = crate::task::GroupId::allocate();
        let (_leader, leader_completion) = kernel()
            .schedule_with_task_handle(crate::task::new_entrypoint_task(0x1000, group), FutureOwner::Kernel)
            .expect("foreground group member");
        let (_sibling, _sibling_completion) = kernel()
            .schedule_with_task_handle(crate::task::new_entrypoint_task(0x1000, group), FutureOwner::Kernel)
            .expect("foreground sibling");
        let (background, _background_completion) = spawn_paired("[T] background-pipeline-stage");

        assert_eq!(kernel().kill_task(leader_completion), Ok(()));

        assert_ne!(
            services().task_manager.borrow().get_state(background),
            crate::task::TaskState::Terminated,
            "a different program's background stage is not a group member"
        );
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_drops_the_task_whose_stack_bytes_the_sweep_never_frees() {
        install_kill_stage();
        let (victim, completion) = spawn_paired("[T] kill-stack-drop");
        let group = services()
            .task_manager
            .borrow()
            .get_group(victim)
            .expect("the victim has a group");
        assert!(
            services().memory_manager.group_bytes(group) > 0,
            "the victim's stack is accounted to its group"
        );

        assert_eq!(kernel().kill_task(completion), Ok(()));

        assert_eq!(
            services().memory_manager.group_bytes(group),
            0,
            "deallocate_by_owner never matches Stack: only the dying Task's field drops free it"
        );
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn exit_drops_the_task_when_the_scheduler_removes_it() {
        install_kill_stage();
        let (victim, _completion) = spawn_paired("[T] exit-stack-drop");
        let group = services()
            .task_manager
            .borrow()
            .get_group(victim)
            .expect("the victim has a group");
        kernel().execution_state.current_task = Some(victim);

        let terminated = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            kernel().terminate_with_status(system::exit::clean_status(0).unwrap())
        }));
        assert!(terminated.is_err());
        assert!(
            services().memory_manager.group_bytes(group) > 0,
            "the dying task's stack outlives the group sweep: its Task is still in the arena"
        );

        services().scheduler.borrow_mut().handle_termination(victim);

        assert_eq!(
            services().memory_manager.group_bytes(group),
            0,
            "handle_termination removes the Task and its field drops free the stack block"
        );
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    fn heap_used() -> usize {
        let stats = MEMORY_MANAGER.stats();
        stats.total_bytes - stats.free_bytes
    }

    #[test]
    fn a_schedule_failure_after_elf_construction_releases_the_group() {
        install_kill_stage();
        let elf = crate::elf::tests::minimal_elf64_fixture(0);
        let before = heap_used();
        let fillers = exhaust_future_registry();
        let result = kernel().load_elf_program(
            "[T] elf-no-slot",
            &elf,
            b"elf-no-slot\0".to_vec(),
            FutureOwner::Kernel,
        );
        release_future_registry(fillers);
        assert!(matches!(result, Err(ElfError::CannotBeScheduled)));
        assert_eq!(heap_used(), before, "a program that never got scheduled leaves no stamped block");
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    fn load_group_leader(name: &'static str, blob: &'static [u8]) -> (TaskHandle, FutureHandle, crate::task::GroupId) {
        let elf = crate::elf::tests::minimal_elf64_fixture(0);
        let leader_completion = kernel()
            .load_elf_program(name, &elf, blob.to_vec(), FutureOwner::Kernel)
            .expect("load the elf program");
        let leader = services()
            .future_registry
            .borrow_mut()
            .completion_owner(leader_completion)
            .expect("the completion names its task");
        let group = services()
            .task_manager
            .borrow()
            .get_group(leader)
            .expect("the leader has a group");
        assert!(services().memory_manager.group_bytes(group) > 0);
        (leader, leader_completion, group)
    }

    #[test]
    fn kill_of_a_loaded_program_reclaims_its_whole_group() {
        install_kill_stage();
        let (_leader, leader_completion, group) = load_group_leader("elf-kill", b"elf-kill\0");
        let (_sibling, sibling_completion) = kernel()
            .schedule_with_task_handle(
                crate::task::new_entrypoint_task(0x1000, group),
                FutureOwner::Kernel,
            )
            .expect("spawn a sibling into the loaded group");

        assert_eq!(kernel().kill_task(leader_completion), Ok(()));
        assert_eq!(services().memory_manager.group_bytes(group), 0);
        assert_eq!(completion_status(leader_completion), system::exit::interrupted_status());
        assert_eq!(completion_status(sibling_completion), system::exit::interrupted_status());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn faulting_program_tears_down_the_real_group_and_restores_current_task() {
        let outside = install_kill_stage();
        let group = crate::task::GroupId::allocate();
        let (current, current_completion) = kernel()
            .schedule_with_task_handle(
                crate::task::new_entrypoint_task(0x1000, group),
                FutureOwner::Kernel,
            )
            .expect("schedule the faulting member");
        let (sibling, sibling_completion) = kernel()
            .schedule_with_task_handle(
                crate::task::new_entrypoint_task(0x1000, group),
                FutureOwner::Kernel,
            )
            .expect("schedule the sibling");
        let layout = core::alloc::Layout::from_size_align(2048, 8).unwrap();
        let owned = services()
            .memory_manager
            .allocate(layout, crate::platform::memory::BlockTag::Group(group));
        assert!(owned.is_some());
        let group_future = services()
            .future_registry
            .borrow_mut()
            .register(
                Box::new(TaskCompletionFuture::owned_by(outside)),
                FutureOwner::Group(group),
            )
            .expect("register a group-owned future");
        let before = services().memory_manager.group_bytes(group);
        kernel().execution_state.current_task = Some(current);

        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            kernel().end_faulting_program(system::exit::faulted_status())
        }));
        assert!(outcome.is_err());
        assert_eq!(kernel().execution_state.current_task, Some(current));
        assert_eq!(services().task_manager.borrow().get_state(current), crate::task::TaskState::Terminated);
        assert_eq!(services().task_manager.borrow().get_state(sibling), crate::task::TaskState::Terminated);
        assert_eq!(completion_status(current_completion), system::exit::faulted_status());
        assert_eq!(completion_status(sibling_completion), system::exit::faulted_status());
        assert_eq!(services().future_registry.borrow_mut().get(group_future), None);
        assert!(services().memory_manager.group_bytes(group) < before);

        services().scheduler.borrow_mut().handle_termination(current);
        assert_eq!(services().memory_manager.group_bytes(group), 0);
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn a_loaded_program_group_survives_until_the_last_member_dies_via_exit() {
        install_kill_stage();
        let (leader, _leader_completion, group) = load_group_leader("elf-exit", b"elf-exit\0");
        let (sibling, _sibling_completion) = kernel()
            .schedule_with_task_handle(
                crate::task::new_entrypoint_task(0x1000, group),
                FutureOwner::Group(group),
            )
            .expect("spawn a sibling into the loaded group");

        kernel().execution_state.current_task = Some(leader);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            kernel().terminate_with_status(system::exit::clean_status(0).unwrap())
        }));
        assert!(outcome.is_err());
        services().scheduler.borrow_mut().handle_termination(leader);
        assert!(
            services().memory_manager.group_bytes(group) > 0,
            "the image must outlive the first member while a sibling can still execute it"
        );

        kernel().execution_state.current_task = Some(sibling);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            kernel().terminate_with_status(system::exit::clean_status(0).unwrap())
        }));
        assert!(outcome.is_err());
        assert!(
            services().memory_manager.group_bytes(group) > 0,
            "the dying member's stack outlives the sweep until the scheduler removes it"
        );
        services().scheduler.borrow_mut().handle_termination(sibling);
        assert_eq!(services().memory_manager.group_bytes(group), 0);
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_discards_the_owners_other_futures_and_spares_the_completion() {
        install_kill_stage();
        let (victim, completion) = spawn_paired("[T] kill-swept");
        let sleeper = services()
            .future_registry
            .borrow_mut()
            .register(Box::new(TimeFuture::owned_by(victim)), FutureOwner::Kernel)
            .expect("register the victim's sleep future");

        assert_eq!(kernel().kill_task(completion), Ok(()));

        assert_eq!(services().future_registry.borrow_mut().get(sleeper), None);
        assert_eq!(completion_status(completion), system::exit::interrupted_status());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_closes_the_victims_ipc_connections() {
        install_kill_stage();
        services()
            .ipc_manager
            .borrow_mut()
            .bind_service("kill/ipc", None)
            .expect("bind the kill-ipc service");
        let (victim, completion) = spawn_paired("[T] kill-ipc");
        let connection = services()
            .ipc_manager
            .borrow_mut()
            .connect("kill/ipc", victim)
            .expect("victim connects");
        let server = add_created_task("[T] kill-ipc-server");

        assert_eq!(kernel().kill_task(completion), Ok(()));

        assert_eq!(
            services().ipc_manager.borrow_mut().send_message(
                server,
                &system::ipc::Message::new(
                    connection.pack() as u32,
                    &[0u8; system::ipc::MESSAGE_PAYLOAD_BYTES]
                )
            ),
            Err(crate::ipc::errors::IpcSendError::ConnectionNotFound)
        );
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_abandons_the_parked_receive_on_the_victims_connection() {
        install_kill_stage();
        services()
            .ipc_manager
            .borrow_mut()
            .bind_service("kill/park", None)
            .expect("bind the kill-park service");
        let (victim, completion) = spawn_paired("[T] kill-park");
        let connection = services()
            .ipc_manager
            .borrow_mut()
            .connect("kill/park", victim)
            .expect("victim connects");
        let parked = services()
            .ipc_manager
            .borrow_mut()
            .receive_message_async(connection, FutureOwner::Kernel, victim)
            .unwrap();
        assert_eq!(
            services().future_registry.borrow_mut().get(parked),
            Some(false)
        );

        assert_eq!(kernel().kill_task(completion), Ok(()));

        assert_eq!(services().future_registry.borrow_mut().get(parked), None);
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    fn exhaust_future_registry() -> Vec<FutureHandle> {
        let mut fillers = Vec::new();
        while let Some(handle) = services()
            .future_registry
            .borrow_mut()
            .register(Box::new(TimeFuture::owned_by(crate::task::TaskHandle::new(u16::MAX, 0))), FutureOwner::Kernel)
        {
            fillers.push(handle);
        }
        fillers
    }

    fn release_future_registry(fillers: Vec<FutureHandle>) {
        for handle in fillers {
            services().future_registry.borrow_mut().consume(handle).unwrap();
        }
    }

    #[test]
    fn timer_start_reports_exhaustion_instead_of_panicking() {
        crate::kernel_services::init();
        let scheduler = add_created_task("[T] exhausted-timer-scheduler");
        let timer_caller = add_created_task("[T] exhausted-timer-caller");
        install_stub_kernel(scheduler, Some(timer_caller), false, false);
        let fillers = exhaust_future_registry();
        assert_eq!(kernel().timer_start(1, FutureOwner::Kernel), None);
        release_future_registry(fillers);
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn schedule_refuses_a_task_when_the_registry_is_exhausted() {
        crate::kernel_services::init();
        let scheduler = add_created_task("[T] ghost-scheduler");
        install_stub_kernel(scheduler, None, false, false);
        let fillers = exhaust_future_registry();
        let live_before = services().task_manager.borrow().snapshot_processes().len();
        let task = Task::new("[T] ghost-attempt", 0x1000, 0);
        assert_eq!(
            kernel().schedule_with_task_handle(task, FutureOwner::Kernel),
            Err(())
        );
        assert_eq!(
            services().task_manager.borrow().snapshot_processes().len(),
            live_before
        );
        release_future_registry(fillers);
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn termination_of_the_last_group_member_reclaims_the_groups_futures() {
        crate::kernel_services::init();
        let scheduler = add_created_task("[T] reclaim-hook-scheduler");
        let dying = add_created_task("[T] reclaim-hook-dying");
        install_stub_kernel(scheduler, Some(dying), false, false);
        let dying_group = services().task_manager.borrow().get_group(dying).unwrap();
        let parent_group = services().task_manager.borrow().get_group(scheduler).unwrap();

        let abandoned = services()
            .future_registry
            .borrow_mut()
            .register(Box::new(TimeFuture::owned_by(crate::task::TaskHandle::new(u16::MAX, 0))), FutureOwner::Group(dying_group))
            .unwrap();
        let report_to_parent = services()
            .future_registry
            .borrow_mut()
            .register(Box::new(TaskCompletionFuture::owned_by(dying)), FutureOwner::Group(parent_group))
            .unwrap();
        services().task_manager.borrow_mut().set_completion_future(dying, report_to_parent);

        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            kernel().terminate_with_status(system::exit::clean_status(5).unwrap())
        }));
        assert!(outcome.is_err());

        assert_eq!(services().future_registry.borrow_mut().get(abandoned), None);
        let report = services().future_registry.borrow_mut().consume(report_to_parent).unwrap();
        let report = report.into_any().downcast::<TaskCompletionFuture>().unwrap();
        assert!(report.is_completed());
        assert_eq!(report.status(), system::exit::clean_status(5).unwrap());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn terminate_wakes_a_parked_waiter_with_the_status_and_spares_the_completion() {
        install_kill_stage();
        let (victim, completion) = spawn_paired("[T] exit-waited");
        let watcher = add_created_task("[T] exit-watcher");
        services().future_registry.borrow_mut().register_waiter(completion, watcher);
        let sleeper = services()
            .future_registry
            .borrow_mut()
            .register(Box::new(TimeFuture::owned_by(victim)), FutureOwner::Kernel)
            .expect("register the victim's sleep future");
        kernel().execution_state.current_task = Some(victim);

        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            kernel().terminate_with_status(system::exit::clean_status(7).unwrap())
        }));
        assert!(outcome.is_err());

        assert_eq!(
            services().task_manager.borrow().get_state(watcher),
            crate::task::TaskState::Ready
        );
        assert_eq!(completion_status(completion), system::exit::clean_status(7).unwrap());
        assert_eq!(services().future_registry.borrow_mut().get(sleeper), None);
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn terminate_surrenders_the_dying_tasks_io_grants() {
        install_kill_stage();
        let authority = kernel().ports.io;
        let (victim, _completion) = spawn_paired("[T] exit-ports");
        authority
            .acquire(victim, 0x630, 0x10)
            .expect("victim acquires the range");
        kernel().execution_state.current_task = Some(victim);

        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            kernel().terminate_with_status(system::exit::clean_status(0).unwrap())
        }));
        assert!(outcome.is_err());

        let heir = add_created_task("[T] exit-port-heir");
        assert!(authority.acquire(heir, 0x630, 0x10).is_ok());
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn cancel_a_pending_timer_releases_the_slot_and_the_queue_entry() {
        install_kill_stage();
        let handle = kernel().timer_start(50, FutureOwner::Kernel).expect("start the timer");

        assert_eq!(kernel().cancel_future(handle), Ok(()));

        assert_eq!(services().future_registry.borrow_mut().get(handle), None);
        let expired = services().timer_manager.borrow_mut().pop_expired(1000).unwrap_or_default();
        assert!(!expired.contains(&handle));
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn cancel_a_timer_with_a_waiter_wakes_it_to_a_cancelled_future() {
        install_kill_stage();
        let waiter = add_created_task("[T] cancel-timer-waiter");
        services().task_manager.borrow_mut().set_state(waiter, crate::task::TaskState::Blocked);
        let handle = kernel().timer_start(50, FutureOwner::Kernel).expect("start the timer");
        services().future_registry.borrow_mut().register_waiter(handle, waiter);

        assert_eq!(kernel().cancel_future(handle), Ok(()));

        assert_eq!(
            services().task_manager.borrow().get_state(waiter),
            crate::task::TaskState::Ready
        );
        assert_eq!(services().future_registry.borrow_mut().get(handle), Some(true));
        let consumed = services()
            .future_registry
            .borrow_mut()
            .consume(handle)
            .expect("the cancelled future stays for its waiter");
        assert_eq!(consumed.report(), FutureReport::Failed(ErrorCode::FutureCancelled));
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn cancel_a_pending_futex_releases_its_slot_and_waiter() {
        install_kill_stage();
        let ghost = crate::task::TaskHandle::new(u16::MAX, 0);
        let owner = FutureOwner::Kernel;
        let key = crate::future::futex::FutexKey::new(owner, 0x2000);
        let handle = services()
            .future_registry
            .borrow_mut()
            .register_futex(crate::future::futex::FutexFuture::owned_by(ghost), owner, key)
            .expect("register the futex");

        assert_eq!(kernel().cancel_future(handle), Ok(()));

        assert_eq!(services().future_registry.borrow_mut().get(handle), None);
        assert_eq!(services().future_registry.borrow_mut().futex_wake(owner, 0x2000, 1), 0);
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn cancelling_a_futex_waitset_child_wakes_the_set() {
        install_kill_stage();
        let ghost = crate::task::TaskHandle::new(u16::MAX, 0);
        let owner = FutureOwner::Kernel;
        let key = crate::future::futex::FutexKey::new(owner, 0x2000);
        let set;
        let child;
        {
            let registry = services().future_registry.borrow_mut();
            set = registry
                .register(Box::new(WaitsetFuture::owned_by(ghost)), owner)
                .expect("register the waitset");
            child = registry
                .register_futex(crate::future::futex::FutexFuture::owned_by(ghost), owner, key)
                .expect("register the futex");
            registry.attach(set, child, 7).expect("attach the futex");
        }
        let waiter = add_created_task("[T] cancel-futex-set-waiter");
        services().task_manager.borrow_mut().set_state(waiter, crate::task::TaskState::Blocked);
        services().future_registry.borrow_mut().register_waiter(set, waiter);

        assert_eq!(kernel().cancel_future(child), Ok(()));

        assert_eq!(services().task_manager.borrow().get_state(waiter), crate::task::TaskState::Ready);
        assert_eq!(services().future_registry.borrow_mut().get(child), Some(true));
        match services().future_registry.borrow_mut().take_pending(set) {
            WaitsetTake::Event(event) => {
                assert_eq!(event.child, child.pack() as u32);
                assert_eq!(event.tag, 7);
            }
            other => panic!("expected the cancelled futex event, got {other:?}"),
        }
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn cancel_a_pending_receive_releases_the_parked_entry_and_the_next_message_reaches_a_fresh_receive() {
        install_kill_stage();
        services()
            .ipc_manager
            .borrow_mut()
            .bind_service("cancel/recv", None)
            .expect("bind the cancel-recv service");
        let client = add_created_task("[T] cancel-recv-client");
        let connection = services()
            .ipc_manager
            .borrow_mut()
            .connect("cancel/recv", client)
            .expect("the client connects");
        let parked = services()
            .ipc_manager
            .borrow_mut()
            .receive_message_async(connection, FutureOwner::Kernel, client)
            .expect("park the receive");

        assert_eq!(kernel().cancel_future(parked), Ok(()));

        assert_eq!(services().future_registry.borrow_mut().get(parked), None);
        let fresh = services()
            .ipc_manager
            .borrow_mut()
            .receive_message_async(connection, FutureOwner::Kernel, client)
            .expect("park the fresh receive");
        let server = add_created_task("[T] cancel-recv-server");
        let message = system::ipc::Message::new(
            connection.pack() as u32,
            &[0x5C; system::ipc::MESSAGE_PAYLOAD_BYTES],
        );
        assert_eq!(services().ipc_manager.borrow_mut().send_message(server, &message), Ok(()));
        assert_eq!(services().future_registry.borrow_mut().get(fresh), Some(true));
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn cancel_a_pending_accept_releases_the_parked_entry_and_the_next_message_reaches_a_fresh_accept() {
        install_kill_stage();
        let binding = services()
            .ipc_manager
            .borrow_mut()
            .bind_service("cancel/accept", None)
            .expect("bind the cancel-accept service");
        let server = add_created_task("[T] cancel-accept-server");
        let parked = services()
            .ipc_manager
            .borrow_mut()
            .accept_message_async(binding, FutureOwner::Kernel, server)
            .expect("park the accept");

        assert_eq!(kernel().cancel_future(parked), Ok(()));

        assert_eq!(services().future_registry.borrow_mut().get(parked), None);
        let fresh = services()
            .ipc_manager
            .borrow_mut()
            .accept_message_async(binding, FutureOwner::Kernel, server)
            .expect("park the fresh accept");
        let client = add_created_task("[T] cancel-accept-client");
        let connection = services()
            .ipc_manager
            .borrow_mut()
            .connect("cancel/accept", client)
            .expect("the client connects");
        let message = system::ipc::Message::new(
            connection.pack() as u32,
            &[0x63; system::ipc::MESSAGE_PAYLOAD_BYTES],
        );
        assert_eq!(services().ipc_manager.borrow_mut().send_message(client, &message), Ok(()));
        assert_eq!(services().future_registry.borrow_mut().get(fresh), Some(true));
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn cancel_answers_already_completed_and_leaves_a_completed_timer_for_its_caller() {
        install_kill_stage();
        let handle = kernel().timer_start(50, FutureOwner::Kernel).expect("start the timer");
        services().timer_handler.complete_timer_future(handle);

        assert_eq!(kernel().cancel_future(handle), Err(CancelError::AlreadyCompleted));

        assert_eq!(services().future_registry.borrow_mut().get(handle), Some(true));
        let _ = services()
            .future_registry
            .borrow_mut()
            .consume(handle)
            .expect("the completed future stays consumable");
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn cancel_a_waitset_child_detaches_it_and_the_set_still_wakes_on_its_other_children() {
        install_kill_stage();
        let ghost = crate::task::TaskHandle::new(u16::MAX, 0);
        let set;
        let first;
        let second;
        {
            let registry = services().future_registry.borrow_mut();
            set = registry
                .register(Box::new(WaitsetFuture::owned_by(ghost)), FutureOwner::Kernel)
                .expect("register the waitset");
            first = registry
                .register(Box::new(TimeFuture::owned_by(ghost)), FutureOwner::Kernel)
                .expect("register the first child");
            second = registry
                .register(Box::new(TimeFuture::owned_by(ghost)), FutureOwner::Kernel)
                .expect("register the second child");
            registry.attach(set, first, 1).expect("attach the first child");
            registry.attach(set, second, 2).expect("attach the second child");
        }

        assert_eq!(kernel().cancel_future(first), Ok(()));

        assert_eq!(services().future_registry.borrow_mut().get(first), None);
        assert!(matches!(
            services().future_registry.borrow_mut().take_pending(set),
            WaitsetTake::Empty
        ));

        let waiter = add_created_task("[T] cancel-set-waiter");
        services().task_manager.borrow_mut().set_state(waiter, crate::task::TaskState::Blocked);
        services().future_registry.borrow_mut().register_waiter(set, waiter);
        services().future_registry.borrow_mut().complete(second);

        assert_eq!(
            services().task_manager.borrow().get_state(waiter),
            crate::task::TaskState::Ready
        );
        match services().future_registry.borrow_mut().take_pending(set) {
            WaitsetTake::Event(event) => {
                assert_eq!(event.child, second.pack() as u32);
                assert_eq!(event.tag, 2);
            }
            other => panic!("expected the surviving child's event, got {other:?}"),
        }
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn cancel_a_waitset_is_refused_and_leaves_it_intact() {
        install_kill_stage();
        let set = services()
            .future_registry
            .borrow_mut()
            .register(
                Box::new(WaitsetFuture::owned_by(crate::task::TaskHandle::new(u16::MAX, 0))),
                FutureOwner::Kernel,
            )
            .expect("register the waitset");

        assert_eq!(kernel().cancel_future(set), Err(CancelError::NotCancellable));

        assert_eq!(services().future_registry.borrow_mut().get(set), Some(false));
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn cancel_a_task_completion_future_is_refused() {
        install_kill_stage();
        let (_victim, completion) = spawn_paired("[T] cancel-completion");

        assert_eq!(kernel().cancel_future(completion), Err(CancelError::NotCancellable));

        assert_eq!(services().future_registry.borrow_mut().get(completion), Some(false));
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn cancel_of_a_stale_handle_reports_consumed() {
        install_kill_stage();
        let handle = kernel().timer_start(50, FutureOwner::Kernel).expect("start the timer");
        let _ = services().future_registry.borrow_mut().consume(handle).expect("consume the timer");

        assert_eq!(kernel().cancel_future(handle), Err(CancelError::Consumed));
        assert_eq!(
            kernel().cancel_future(FutureHandle::new(999, 7)),
            Err(CancelError::Consumed)
        );
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn cancel_one_timer_among_a_thousand_queue_entries_stays_within_the_bound() {
        install_kill_stage();
        let ghost = crate::task::TaskHandle::new(u16::MAX, 0);
        let mut handles = Vec::new();
        for index in 0..1000 {
            let handle = services()
                .future_registry
                .borrow_mut()
                .register(Box::new(TimeFuture::owned_by(ghost)), FutureOwner::Kernel)
                .expect("register a bound filler");
            services().timer_manager.borrow_mut().add_sleep(0, 2000 + index as u64, handle);
            handles.push(handle);
        }
        let doomed = handles[500];

        assert_eq!(kernel().cancel_future(doomed), Ok(()));

        assert_eq!(services().future_registry.borrow_mut().get(doomed), None);
        let expired = services().timer_manager.borrow_mut().pop_expired(5000).unwrap_or_default();
        assert!(!expired.contains(&doomed));
        for handle in handles {
            let _ = services().future_registry.borrow_mut().consume(handle);
        }
        *KERNEL_PTR.borrow_mut() = null_mut();
    }

    #[test]
    fn cancel_one_parked_receive_among_a_thousand_prunes_the_list_and_stays_usable() {
        install_kill_stage();
        services()
            .ipc_manager
            .borrow_mut()
            .bind_service("cancel/park-bound", None)
            .expect("bind the cancel-park-bound service");
        let client = add_created_task("[T] cancel-park-bound-client");
        let connection = services()
            .ipc_manager
            .borrow_mut()
            .connect("cancel/park-bound", client)
            .expect("the client connects");
        let mut parked = Vec::new();
        for _ in 0..1000 {
            parked.push(
                services()
                    .ipc_manager
                    .borrow_mut()
                    .receive_message_async(connection, FutureOwner::Kernel, client)
                    .expect("park a bound filler"),
            );
        }
        let doomed = parked[500];

        assert_eq!(kernel().cancel_future(doomed), Ok(()));

        assert_eq!(services().future_registry.borrow_mut().get(doomed), None);
        let server = add_created_task("[T] cancel-park-bound-server");
        let message = system::ipc::Message::new(
            connection.pack() as u32,
            &[0x4B; system::ipc::MESSAGE_PAYLOAD_BYTES],
        );
        assert_eq!(services().ipc_manager.borrow_mut().send_message(server, &message), Ok(()));
        assert_eq!(services().future_registry.borrow_mut().get(parked[0]), Some(true));
        for handle in parked {
            let _ = services().future_registry.borrow_mut().consume(handle);
        }
        *KERNEL_PTR.borrow_mut() = null_mut();
    }
}

#[cfg(not(test))]
pub fn bootstrap(
    memory_blocks: &MemoryBlocks,
    default_output: &'static dyn KernelOutput,
) {
    setup_default_output(default_output);
    MEMORY_MANAGER.bootstrap(memory_blocks);
    MEMORY_MANAGER.print_config();
    kprintln!("[KERNEL] Bootstrapped");
}

extern "C" fn main_thread_run() -> ! {
    crate::scheduler::Scheduler::run();

    panic!("Kernel main thread returned");
}
