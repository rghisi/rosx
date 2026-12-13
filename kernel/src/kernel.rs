use crate::platform::cpu::Cpu;
use crate::platform::elf::ElfArch;
#[cfg(not(test))]
use crate::platform::output::{KernelOutput, setup_default_output};
use crate::future::{FutureOwner, TaskCompletionFuture, TimeFuture};
use crate::future::waitset::WaitsetTake;
use system::waitset::WaitEvent;
use crate::platform::platform::Platform;
use crate::kernel_services::services;
#[cfg(not(test))]
use crate::kprintln;
use crate::port_authority::PortAuthority;
use crate::platform::portio::PortIo;

use crate::lifecycle::{KillError, TaskLifecycle};
use crate::ports::driven::ForRequestingResched;
use crate::state::ExecutionState;
use crate::platform::dyn_platform::{DynCpu, DynElfArch, DynPortIo, DynPlatform};
use crate::task::{SharedTask, TaskFactory, TaskHandle, YieldReason};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::marker::PhantomData;
use core::ptr::null_mut;
use crate::collections::arena::Error;
use crate::elf::ElfError;
use crate::future::Future;
use crate::handle::FutureHandle;
use crate::memory::memory_manager::MEMORY_MANAGER;
#[cfg(not(test))]
use crate::memory::MemoryBlocks;
use crate::kernel_cell::KernelCell;

static KERNEL_CTX: KernelCell<*mut ()> = KernelCell::new(null_mut());

/// The one live kernel, typed by the caller's turbofish over the erased slot — a static
/// naming `P` is impossible (E0401, one cell shared across monomorphizations). Invariant:
/// exactly one live `Kernel<P>` per boot; `setup` writes the slot before IF=1. Rationale
/// and evidence: docs/rationale/erased-kernel-locator.md.
pub fn kernel<P: Platform>() -> &'static mut Kernel<P> {
    unsafe { &mut *(*KERNEL_CTX.borrow() as *mut Kernel<P>) }
}

pub(crate) trait RegisteredKernel {
    fn switch_to_task(&self, handle: TaskHandle) -> TaskHandle;
    fn system_time(&self) -> u64;
}

struct RegisteredKernelImpl<P: Platform>(PhantomData<P>);

impl<P: Platform + 'static> RegisteredKernel for RegisteredKernelImpl<P> {
    fn switch_to_task(&self, handle: TaskHandle) -> TaskHandle {
        kernel::<P>().execution_state.switch_to_task(handle)
    }
    fn system_time(&self) -> u64 {
        kernel::<P>().get_system_time()
    }
}

static REGISTERED_KERNEL: KernelCell<Option<&'static dyn RegisteredKernel>> = KernelCell::new(None);

pub fn register_kernel<P: Platform + 'static>() {
    REGISTERED_KERNEL.replace(Some(Box::leak(Box::new(RegisteredKernelImpl::<P>(PhantomData)))));
}

pub(crate) fn registered_kernel() -> &'static dyn RegisteredKernel {
    match *REGISTERED_KERNEL.borrow() {
        Some(kernel) => kernel,
        None => panic!("no kernel registered: the arch entry must call register_kernel before the first context switch"),
    }
}

pub(crate) struct PortAccess<P: Platform> {
    pub(crate) authority: &'static PortAuthority,
    pub(crate) bus: P::PortIo,
}

pub struct Kernel<P: Platform> {
    cpu: P::Cpu,
    pub(crate) task_factory: TaskFactory<P::ElfArch>,
    pub(crate) ports: PortAccess<P>,
    lifecycle: TaskLifecycle,
    pub(crate) execution_state: ExecutionState<P::Cpu>,
}

impl Kernel<DynPlatform> {
    pub fn new<P: Platform>() -> Self
    where
        P::Cpu: Default,
        P::ElfArch: Default,
        P::PortIo: Default,
    {
        let cpu: &'static dyn Cpu = Box::leak(Box::new(P::Cpu::default()));
        let elf_arch: &'static dyn ElfArch = Box::leak(Box::new(P::ElfArch::default()));
        let port_authority = Box::leak(Box::new(PortAuthority::new(P::PORT_POOL)));
        let port_io: &'static dyn PortIo = Box::leak(Box::new(P::PortIo::default()));
        crate::kernel_services::init();
        crate::irq_guard::init_cpu(cpu);
        let task_factory = TaskFactory::new(services().memory_manager, DynElfArch(elf_arch));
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

        Kernel {
            cpu: DynCpu(cpu),
            task_factory,
            ports: PortAccess {
                authority: port_authority,
                bus: DynPortIo(port_io),
            },
            lifecycle: TaskLifecycle::production(port_authority),
            execution_state: ExecutionState::new(scheduler_task_handler, DynCpu(cpu)),
        }
    }

    pub fn setup(&mut self) {
        *KERNEL_CTX.borrow_mut() = self as *mut Kernel<DynPlatform> as *mut ();
        self.execution_state.resched.clear();
        let cpu = self.cpu.0;
        cpu.setup();
        let idle_task = self.task_factory.idle(cpu);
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
            .prepare_entry(cpu);
        let _ = services().scheduler.borrow_mut().set_idle_task(task_handle);
    }
}

impl<P: Platform> Kernel<P> {
    pub fn start(&mut self) {
        let main_thread_handle = self.execution_state.scheduler;
        let scheduler_thread_stack_pointer = services()
            .task_manager
            .borrow()
            .get_task_stack_pointer(main_thread_handle);
        self.cpu.enable_interrupts();
        self.execution_state.forbid_preemption();
        let state_pointer = &mut self.execution_state as *mut ExecutionState<P::Cpu> as *mut usize;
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
                unsafe { self.task_factory.blocks().sweep_group(group) };
                Err(ElfError::CannotBeScheduled)
            }
        }
    }

    pub fn sleep(&mut self, millis: u64, owner: FutureOwner) -> Result<(), ()> {
        let sleeper = self.execution_state.current_task();
        let future = Box::new(TimeFuture::owned_by(sleeper));
        let Some(handle) = services().future_registry.borrow_mut().register(future, owner) else {
            return Err(());
        };
        services().timer_manager.borrow_mut().add_sleep(
            kernel::<DynPlatform>().get_system_time(),
            millis,
            handle,
        );
        let _ = self.wait_future(handle);
        Ok(())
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

    pub fn request_resched(&self) {
        self.execution_state.resched.request_resched();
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

    pub(crate) fn kill_task(&mut self, completion: FutureHandle) -> Result<(), KillError> {
        self.without_preemption(|kernel| {
            kernel.lifecycle.kill(completion, kernel.execution_state.current_task)
        })
    }

    #[inline]
    fn without_preemption<R>(&mut self, run: impl FnOnce(&mut Kernel<P>) -> R) -> R {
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

    #[inline(always)]
    pub fn get_system_time(&self) -> u64 {
        self.cpu.get_system_time()
    }

    fn schedule_task(&mut self, task_handle: TaskHandle) {
        {
            let result = services().task_manager.borrow_mut().borrow_task_mut(task_handle);
            match result {
                Ok(task) => {
                    task.prepare_entry(&self.cpu);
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
    use crate::platform::elf::ElfArch;
    use crate::platform::portio::{PortIo, PortRange};
    use crate::ports::driven::ForGroupMemory;
    use crate::state::ExecutionContext;
    use crate::task::Task;

    const STUB_PORT_POOL: &[PortRange] = &[PortRange::new(0x620, 0x62F), PortRange::new(0x630, 0x63F)];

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

    pub(crate) fn stub_kernel(scheduler: TaskHandle, current_task: Option<TaskHandle>, preemption_enabled: bool) -> &'static mut Kernel<DynPlatform> {
        let cpu = Box::leak(Box::new(StubCpu)) as &'static dyn Cpu;
        let port_authority = Box::leak(Box::new(PortAuthority::new(STUB_PORT_POOL)));
        let mut execution_state = ExecutionState::new(scheduler, DynCpu(cpu));
        execution_state.current_task = current_task;
        execution_state.execution_context = ExecutionContext::UserTask;
        if preemption_enabled {
            execution_state.allow_preemption();
        }
        let kernel: &'static mut Kernel<DynPlatform> = Box::leak(Box::new(Kernel {
            cpu: DynCpu(cpu),
            task_factory: TaskFactory::new(
                services().memory_manager,
                DynElfArch(Box::leak(Box::new(StubElfArch)) as &'static dyn ElfArch),
            ),
            ports: PortAccess {
                authority: port_authority,
                bus: DynPortIo(Box::leak(Box::new(StubPortIo)) as &'static dyn PortIo),
            },
            lifecycle: TaskLifecycle::production(port_authority),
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
        *KERNEL_CTX.borrow_mut() = kernel as *mut Kernel<DynPlatform> as *mut ();
    }

    pub(crate) fn uninstall_stub_kernel() {
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    fn yield_reason_of(handle: TaskHandle) -> Option<YieldReason> {
        services().task_manager.borrow().get_yield_reason(handle)
    }

    fn install_never_preempting_scheduler() {
        services()
            .scheduler
            .borrow_mut()
            .algorithm_mut()
            .set_remaining_quantum(usize::MAX);
    }

    #[test]
    fn consult_without_intent_is_inert() {
        crate::kernel_services::init();
        let scheduler = add_created_task("[T] consult-scheduler");
        let current = add_created_task("[T] consult-current");
        install_stub_kernel(scheduler, Some(current), true, false);
        kernel::<DynPlatform>().maybe_resched();
        assert!(!kernel::<DynPlatform>().execution_state.resched.peek());
        assert_eq!(yield_reason_of(current), None);
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn consult_with_intent_and_enabled_preemption_clears_intent_and_stamps_preemption() {
        crate::kernel_services::init();
        let scheduler = add_created_task("[T] fire-scheduler");
        let current = add_created_task("[T] fire-current");
        install_stub_kernel(scheduler, Some(current), true, true);
        kernel::<DynPlatform>().maybe_resched();
        assert!(!kernel::<DynPlatform>().execution_state.resched.peek());
        assert_eq!(yield_reason_of(current), Some(YieldReason::Preempted));
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn intent_survives_disabled_window_until_next_consult() {
        crate::kernel_services::init();
        let scheduler = add_created_task("[T] defer-scheduler");
        let current = add_created_task("[T] defer-current");
        install_stub_kernel(scheduler, Some(current), false, true);
        kernel::<DynPlatform>().maybe_resched();
        assert!(kernel::<DynPlatform>().execution_state.resched.peek());
        assert_eq!(yield_reason_of(current), None);
        kernel::<DynPlatform>().execution_state.allow_preemption();
        kernel::<DynPlatform>().maybe_resched();
        assert!(!kernel::<DynPlatform>().execution_state.resched.peek());
        assert_eq!(yield_reason_of(current), Some(YieldReason::Preempted));
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn a_verdict_of_no_clears_the_intent_without_switching() {
        crate::kernel_services::init();
        let scheduler = add_created_task("[T] quiet-scheduler");
        let current = add_created_task("[T] quiet-current");
        install_stub_kernel(scheduler, Some(current), true, true);
        install_never_preempting_scheduler();
        kernel::<DynPlatform>().maybe_resched();
        assert!(!kernel::<DynPlatform>().execution_state.resched.peek());
        assert_eq!(yield_reason_of(current), None);
        crate::scheduler::wire_scheduler_for_tests();
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn without_preemption_runs_the_closure_disabled_and_restores_an_enabled_flag() {
        install_kill_stage();
        kernel::<DynPlatform>().execution_state.allow_preemption();

        let (inside, result) = kernel::<DynPlatform>().without_preemption(|kernel| {
            (kernel.execution_state.preemption_allowed(), "done")
        });

        assert!(!inside);
        assert_eq!(result, "done");
        assert!(kernel::<DynPlatform>().execution_state.preemption_allowed());
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn without_preemption_restores_a_disabled_flag() {
        install_kill_stage();
        assert!(!kernel::<DynPlatform>().execution_state.preemption_allowed());

        kernel::<DynPlatform>().without_preemption(|kernel| {
            assert!(!kernel.execution_state.preemption_allowed());
        });

        assert!(!kernel::<DynPlatform>().execution_state.preemption_allowed());
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn without_preemption_restores_false_when_the_closure_allows_preemption() {
        install_kill_stage();
        assert!(!kernel::<DynPlatform>().execution_state.preemption_allowed());

        kernel::<DynPlatform>().without_preemption(|kernel| {
            kernel.execution_state.allow_preemption();
            assert!(kernel.execution_state.preemption_allowed());
        });

        assert!(!kernel::<DynPlatform>().execution_state.preemption_allowed());
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn nested_without_preemption_restores_each_level() {
        install_kill_stage();
        kernel::<DynPlatform>().execution_state.allow_preemption();

        kernel::<DynPlatform>().without_preemption(|outer| {
            assert!(!outer.execution_state.preemption_allowed());
            outer.execution_state.allow_preemption();
            outer.without_preemption(|inner| {
                assert!(!inner.execution_state.preemption_allowed());
            });
            assert!(outer.execution_state.preemption_allowed());
        });

        assert!(kernel::<DynPlatform>().execution_state.preemption_allowed());
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_task_restores_preemption_when_it_was_enabled() {
        install_kill_stage();
        let (_victim, completion) = spawn_paired("[T] kill-restore-on");
        kernel::<DynPlatform>().execution_state.allow_preemption();

        assert_eq!(kernel::<DynPlatform>().kill_task(completion), Ok(()));

        assert!(kernel::<DynPlatform>().execution_state.preemption_allowed());
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_task_keeps_preemption_disabled_when_it_was_disabled() {
        install_kill_stage();
        let (_victim, completion) = spawn_paired("[T] kill-restore-off");
        assert!(!kernel::<DynPlatform>().execution_state.preemption_allowed());

        assert_eq!(kernel::<DynPlatform>().kill_task(completion), Ok(()));

        assert!(!kernel::<DynPlatform>().execution_state.preemption_allowed());
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn schedule_restores_preemption_when_it_was_enabled() {
        install_kill_stage();
        kernel::<DynPlatform>().execution_state.allow_preemption();

        let (_task, _completion) = spawn_paired("[T] sched-restore-on");

        assert!(kernel::<DynPlatform>().execution_state.preemption_allowed());
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn schedule_keeps_preemption_disabled_when_it_was_disabled() {
        install_kill_stage();
        assert!(!kernel::<DynPlatform>().execution_state.preemption_allowed());

        let (_task, _completion) = spawn_paired("[T] sched-restore-off");

        assert!(!kernel::<DynPlatform>().execution_state.preemption_allowed());
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn schedule_restores_preemption_when_the_registry_refuses() {
        install_kill_stage();
        kernel::<DynPlatform>().execution_state.allow_preemption();
        let fillers = exhaust_future_registry();

        let task = Task::new("[T] sched-restore-refused", 0x1000, 0);
        assert_eq!(
            kernel::<DynPlatform>().schedule_with_task_handle(task, FutureOwner::Kernel),
            Err(())
        );

        assert!(kernel::<DynPlatform>().execution_state.preemption_allowed());
        release_future_registry(fillers);
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn request_resched_sets_the_intent_flag() {
        crate::kernel_services::init();
        let scheduler = add_created_task("[T] mark-scheduler");
        install_stub_kernel(scheduler, None, false, false);
        kernel::<DynPlatform>().request_resched();
        assert!(kernel::<DynPlatform>().execution_state.resched.peek());
        *KERNEL_CTX.borrow_mut() = null_mut();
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
        *KERNEL_CTX.borrow_mut() = null_mut();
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
        assert!(kernel::<DynPlatform>().execution_state.resched.peek());
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    pub(crate) fn spawn_paired(name: &'static str) -> (TaskHandle, crate::handle::FutureHandle) {
        let task = Task::new(name, 0x1000, 0);
        kernel::<DynPlatform>()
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
    fn kill_ready_task_stamps_interrupted_and_clears_it_away() {
        install_kill_stage();
        let (victim, completion) = spawn_paired("[T] kill-victim");

        assert_eq!(kernel::<DynPlatform>().kill_task(completion), Ok(()));

        assert_eq!(
            services().future_registry.borrow_mut().get(completion),
            Some(true)
        );
        assert_eq!(completion_status(completion), system::exit::interrupted_status());
        assert_eq!(
            services().task_manager.borrow().get_state(victim),
            crate::task::TaskState::Terminated
        );
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_wakes_a_parent_parked_on_the_completion_future() {
        let killer = install_kill_stage();
        let (_victim, completion) = spawn_paired("[T] kill-waited");
        services()
            .future_registry
            .borrow_mut()
            .register_waiter(completion, killer);

        assert_eq!(kernel::<DynPlatform>().kill_task(completion), Ok(()));

        assert_eq!(
            services().task_manager.borrow().get_state(killer),
            crate::task::TaskState::Ready
        );
        *KERNEL_CTX.borrow_mut() = null_mut();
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

        assert_eq!(kernel::<DynPlatform>().kill_task(completion), Ok(()));

        services().future_registry.borrow_mut().notify(gate);
        assert_eq!(
            services().task_manager.borrow().get_state(victim),
            crate::task::TaskState::Terminated
        );
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_after_death_reports_the_target_terminated() {
        install_kill_stage();
        let (_victim, completion) = spawn_paired("[T] kill-twice");

        assert_eq!(kernel::<DynPlatform>().kill_task(completion), Ok(()));
        assert_eq!(
            kernel::<DynPlatform>().kill_task(completion),
            Err(KillError::TargetTerminated)
        );
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_refuses_to_terminate_the_caller_itself() {
        install_kill_stage();
        let (self_handle, self_completion) = spawn_paired("[T] kill-self");
        kernel::<DynPlatform>().execution_state.current_task = Some(self_handle);

        assert_eq!(
            kernel::<DynPlatform>().kill_task(self_completion),
            Err(KillError::TargetRunning)
        );
        assert_ne!(
            services().task_manager.borrow().get_state(self_handle),
            crate::task::TaskState::Terminated
        );
        *KERNEL_CTX.borrow_mut() = null_mut();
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
            kernel::<DynPlatform>().kill_task(foreign),
            Err(KillError::TargetTerminated)
        );
        assert_eq!(
            kernel::<DynPlatform>().kill_task(crate::handle::FutureHandle::new(1234, 9)),
            Err(KillError::TargetTerminated)
        );
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_surrenders_the_targets_port_grants() {
        install_kill_stage();
        let authority = kernel::<DynPlatform>().ports.authority;
        let (victim, completion) = spawn_paired("[T] kill-ports");
        authority
            .acquire(victim, 0x620, 0x62F)
            .expect("victim acquires the range");

        assert_eq!(kernel::<DynPlatform>().kill_task(completion), Ok(()));

        let heir = add_created_task("[T] kill-port-heir");
        assert_eq!(authority.acquire(heir, 0x620, 0x62F), Ok(()));
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_reclaims_the_group_only_when_the_last_member_dies() {
        install_kill_stage();
        let group = crate::task::GroupId::allocate();
        let (_first, first_completion) = kernel::<DynPlatform>()
            .schedule_with_task_handle(crate::task::new_entrypoint_task(0x1000, group), FutureOwner::Group(group))
            .expect("first group member");
        let (_second, second_completion) = kernel::<DynPlatform>()
            .schedule_with_task_handle(crate::task::new_entrypoint_task(0x1000, group), FutureOwner::Group(group))
            .expect("second group member");
        let layout = core::alloc::Layout::from_size_align(2048, 8).unwrap();
        let owned = services()
            .memory_manager
            .allocate(layout, crate::memory::free_list_allocator::BlockOwner::Group(group.value()));
        assert!(owned.is_some());
        assert!(services().memory_manager.group_bytes(group) > 0);

        assert_eq!(kernel::<DynPlatform>().kill_task(first_completion), Ok(()));
        assert!(services().memory_manager.group_bytes(group) > 0);

        assert_eq!(kernel::<DynPlatform>().kill_task(second_completion), Ok(()));
        assert_eq!(services().memory_manager.group_bytes(group), 0);
        *KERNEL_CTX.borrow_mut() = null_mut();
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

        assert_eq!(kernel::<DynPlatform>().kill_task(completion), Ok(()));

        assert_eq!(
            services().memory_manager.group_bytes(group),
            0,
            "deallocate_by_owner never matches Stack: only the dying Task's field drops free it"
        );
        *KERNEL_CTX.borrow_mut() = null_mut();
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
        kernel::<DynPlatform>().execution_state.current_task = Some(victim);

        let terminated = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            kernel::<DynPlatform>().terminate_with_status(system::exit::clean_status(0).unwrap())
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
        *KERNEL_CTX.borrow_mut() = null_mut();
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
        let result = kernel::<DynPlatform>().load_elf_program(
            "[T] elf-no-slot",
            &elf,
            b"elf-no-slot\0".to_vec(),
            FutureOwner::Kernel,
        );
        release_future_registry(fillers);
        assert!(matches!(result, Err(ElfError::CannotBeScheduled)));
        assert_eq!(heap_used(), before, "a program that never got scheduled leaves no stamped block");
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    fn load_group_leader(name: &'static str, blob: &'static [u8]) -> (TaskHandle, FutureHandle, crate::task::GroupId) {
        let elf = crate::elf::tests::minimal_elf64_fixture(0);
        let leader_completion = kernel::<DynPlatform>()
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
    fn a_loaded_program_group_survives_until_the_last_member_dies_via_kill() {
        install_kill_stage();
        let (_leader, leader_completion, group) = load_group_leader("elf-kill", b"elf-kill\0");
        let (_sibling, sibling_completion) = kernel::<DynPlatform>()
            .schedule_with_task_handle(
                crate::task::new_entrypoint_task(0x1000, group),
                FutureOwner::Group(group),
            )
            .expect("spawn a sibling into the loaded group");

        assert_eq!(kernel::<DynPlatform>().kill_task(leader_completion), Ok(()));
        assert!(
            services().memory_manager.group_bytes(group) > 0,
            "the image must outlive the first member while a sibling can still execute it"
        );

        assert_eq!(kernel::<DynPlatform>().kill_task(sibling_completion), Ok(()));
        assert_eq!(services().memory_manager.group_bytes(group), 0);
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn a_loaded_program_group_survives_until_the_last_member_dies_via_exit() {
        install_kill_stage();
        let (leader, _leader_completion, group) = load_group_leader("elf-exit", b"elf-exit\0");
        let (sibling, _sibling_completion) = kernel::<DynPlatform>()
            .schedule_with_task_handle(
                crate::task::new_entrypoint_task(0x1000, group),
                FutureOwner::Group(group),
            )
            .expect("spawn a sibling into the loaded group");

        kernel::<DynPlatform>().execution_state.current_task = Some(leader);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            kernel::<DynPlatform>().terminate_with_status(system::exit::clean_status(0).unwrap())
        }));
        assert!(outcome.is_err());
        services().scheduler.borrow_mut().handle_termination(leader);
        assert!(
            services().memory_manager.group_bytes(group) > 0,
            "the image must outlive the first member while a sibling can still execute it"
        );

        kernel::<DynPlatform>().execution_state.current_task = Some(sibling);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            kernel::<DynPlatform>().terminate_with_status(system::exit::clean_status(0).unwrap())
        }));
        assert!(outcome.is_err());
        assert!(
            services().memory_manager.group_bytes(group) > 0,
            "the dying member's stack outlives the sweep until the scheduler removes it"
        );
        services().scheduler.borrow_mut().handle_termination(sibling);
        assert_eq!(services().memory_manager.group_bytes(group), 0);
        *KERNEL_CTX.borrow_mut() = null_mut();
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

        assert_eq!(kernel::<DynPlatform>().kill_task(completion), Ok(()));

        assert_eq!(services().future_registry.borrow_mut().get(sleeper), None);
        assert_eq!(completion_status(completion), system::exit::interrupted_status());
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_closes_the_victims_ipc_connections() {
        install_kill_stage();
        services()
            .ipc_manager
            .borrow_mut()
            .bind_service("KILL-IPC")
            .expect("bind the kill-ipc service");
        let (victim, completion) = spawn_paired("[T] kill-ipc");
        let connection = services()
            .ipc_manager
            .borrow_mut()
            .connect("KILL-IPC", victim)
            .expect("victim connects");
        let server = add_created_task("[T] kill-ipc-server");

        assert_eq!(kernel::<DynPlatform>().kill_task(completion), Ok(()));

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
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn kill_abandons_the_parked_receive_on_the_victims_connection() {
        install_kill_stage();
        services()
            .ipc_manager
            .borrow_mut()
            .bind_service("KILL-PARK")
            .expect("bind the kill-park service");
        let (victim, completion) = spawn_paired("[T] kill-park");
        let connection = services()
            .ipc_manager
            .borrow_mut()
            .connect("KILL-PARK", victim)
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

        assert_eq!(kernel::<DynPlatform>().kill_task(completion), Ok(()));

        assert_eq!(services().future_registry.borrow_mut().get(parked), None);
        *KERNEL_CTX.borrow_mut() = null_mut();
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
    fn sleep_reports_exhaustion_instead_of_panicking() {
        crate::kernel_services::init();
        let scheduler = add_created_task("[T] exhausted-sleep-scheduler");
        let sleeper = add_created_task("[T] exhausted-sleeper");
        install_stub_kernel(scheduler, Some(sleeper), false, false);
        let fillers = exhaust_future_registry();
        assert_eq!(kernel::<DynPlatform>().sleep(1, FutureOwner::Kernel), Err(()));
        release_future_registry(fillers);
        *KERNEL_CTX.borrow_mut() = null_mut();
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
            kernel::<DynPlatform>().schedule_with_task_handle(task, FutureOwner::Kernel),
            Err(())
        );
        assert_eq!(
            services().task_manager.borrow().snapshot_processes().len(),
            live_before
        );
        release_future_registry(fillers);
        *KERNEL_CTX.borrow_mut() = null_mut();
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
            kernel::<DynPlatform>().terminate_with_status(system::exit::clean_status(5).unwrap())
        }));
        assert!(outcome.is_err());

        assert_eq!(services().future_registry.borrow_mut().get(abandoned), None);
        let report = services().future_registry.borrow_mut().consume(report_to_parent).unwrap();
        let report = report.into_any().downcast::<TaskCompletionFuture>().unwrap();
        assert!(report.is_completed());
        assert_eq!(report.status(), system::exit::clean_status(5).unwrap());
        *KERNEL_CTX.borrow_mut() = null_mut();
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
        kernel::<DynPlatform>().execution_state.current_task = Some(victim);

        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            kernel::<DynPlatform>().terminate_with_status(system::exit::clean_status(7).unwrap())
        }));
        assert!(outcome.is_err());

        assert_eq!(
            services().task_manager.borrow().get_state(watcher),
            crate::task::TaskState::Ready
        );
        assert_eq!(completion_status(completion), system::exit::clean_status(7).unwrap());
        assert_eq!(services().future_registry.borrow_mut().get(sleeper), None);
        *KERNEL_CTX.borrow_mut() = null_mut();
    }

    #[test]
    fn terminate_surrenders_the_dying_tasks_port_grants() {
        install_kill_stage();
        let authority = kernel::<DynPlatform>().ports.authority;
        let (victim, _completion) = spawn_paired("[T] exit-ports");
        authority
            .acquire(victim, 0x630, 0x63F)
            .expect("victim acquires the range");
        kernel::<DynPlatform>().execution_state.current_task = Some(victim);

        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            kernel::<DynPlatform>().terminate_with_status(system::exit::clean_status(0).unwrap())
        }));
        assert!(outcome.is_err());

        let heir = add_created_task("[T] exit-port-heir");
        assert_eq!(authority.acquire(heir, 0x630, 0x63F), Ok(()));
        *KERNEL_CTX.borrow_mut() = null_mut();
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
    crate::scheduler::ActiveScheduler::run();

    panic!("Kernel main thread returned");
}
