pub(crate) mod futures;
pub(crate) mod hosts;
pub(crate) mod io;
pub(crate) mod ipc;
pub(crate) mod memory;
pub(crate) mod port;
pub(crate) mod process;
pub(crate) mod rom;
pub(crate) mod user_memory;

use self::hosts::{KernelFuturesHost, KernelIoHost, KernelIpcHost, KernelMemoryHost, KernelPortHost, KernelProcessHost, KernelRomHost};
use self::user_memory::KernelUserMemory;
use system::syscall_numbers::SyscallNum;

pub(crate) enum Decoded<R> {
    Request(R),
    Reply(usize),
}

#[derive(Debug, PartialEq)]
enum Domain {
    Futures,
    Process,
    Memory,
    Ipc,
    Rom,
    Port,
    Io,
}

fn domain(num: SyscallNum) -> Domain {
    match num {
        SyscallNum::WaitFuture | SyscallNum::IsFutureCompleted | SyscallNum::WaitsetCreate | SyscallNum::WaitsetAttach | SyscallNum::WaitsetDetach | SyscallNum::WaitsetWait | SyscallNum::WaitsetDrop | SyscallNum::TimerStart | SyscallNum::FutexWait | SyscallNum::FutexWake | SyscallNum::FutureCancel => Domain::Futures,
        SyscallNum::Print | SyscallNum::Now | SyscallNum::Spawn | SyscallNum::Yield | SyscallNum::Exit | SyscallNum::LoadElf | SyscallNum::Kill => Domain::Process,
        SyscallNum::Alloc | SyscallNum::Dealloc => Domain::Memory,
        SyscallNum::IpcConnect | SyscallNum::IpcDisconnect | SyscallNum::IpcBind | SyscallNum::IpcSendMessage | SyscallNum::IpcReceiveMessage | SyscallNum::IpcAcceptMessage | SyscallNum::IpcDataWrite | SyscallNum::IpcDataRead | SyscallNum::IpcDataRelease | SyscallNum::IpcListClasses | SyscallNum::IpcListServices => Domain::Ipc,
        SyscallNum::RomMap | SyscallNum::RomRelease => Domain::Rom,
        SyscallNum::PortIn | SyscallNum::PortOut | SyscallNum::PortInBlock | SyscallNum::PortOutBlock | SyscallNum::IrqSubscribe | SyscallNum::IrqClear => Domain::Port,
        SyscallNum::IoAcquire | SyscallNum::IoRelease => Domain::Io,
    }
}

pub fn handle_syscall(num: usize, arg1: usize, arg2: usize, arg3: usize, arg4: usize) -> usize {
    let user = KernelUserMemory;
    match SyscallNum::try_from(num) {
        Ok(request) => match domain(request) {
            Domain::Futures => match futures::decode(request, arg1, arg2, arg3) {
                Decoded::Reply(value) => value,
                Decoded::Request(request) => futures::handle(&KernelFuturesHost, &user, request),
            },
            Domain::Process => match process::decode(request, arg1, arg2, arg3, arg4) {
                Decoded::Reply(value) => value,
                Decoded::Request(request) => process::handle(&KernelProcessHost, &user, request),
            },
            Domain::Memory => match memory::decode(request, arg1, arg2, arg3) {
                Decoded::Reply(value) => value,
                Decoded::Request(request) => memory::handle(&KernelMemoryHost, request),
            },
            Domain::Ipc => match ipc::decode(request, arg1, arg2, arg3, arg4) {
                Decoded::Reply(value) => value,
                Decoded::Request(request) => ipc::handle(&KernelIpcHost, &user, request),
            },
            Domain::Rom => match rom::decode(request, arg1, arg2, arg3) {
                Decoded::Reply(value) => value,
                Decoded::Request(request) => rom::handle(&KernelRomHost, &user, request),
            },
            Domain::Port => match port::decode(request, arg1, arg2, arg3) {
                Decoded::Reply(value) => value,
                Decoded::Request(request) => port::handle(&KernelPortHost, &user, request),
            },
            Domain::Io => match io::decode(request, arg1, arg2, arg3) {
                Decoded::Reply(value) => value,
                Decoded::Request(request) => io::handle(&KernelIoHost, &user, request),
            },
        },
        Err(_) => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::future::{Future, FutureOwner, TimeFuture};
    use crate::handle::FutureHandle;
    use crate::kernel::kernel;
    use crate::kernel::tests::{add_created_task, install_stub_kernel, uninstall_stub_kernel};
    use crate::kernel_services::services;
    use crate::memory::free_list_allocator::BAD_FREE_COUNT;
    use crate::memory::memory_manager::MemoryManager;
    use crate::platform::memory::BlockStore;
    use crate::task::TaskHandle;
    use core::any::Any;
    use core::sync::atomic::Ordering;
    use system::error::ErrorCode;

    struct CompletedFuture {
        owner: TaskHandle,
    }

    impl Future for CompletedFuture {
        fn is_completed(&self) -> bool {
            true
        }

        fn owner(&self) -> TaskHandle {
            self.owner
        }

        fn as_any(&self) -> &dyn Any {
            self
        }

        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }

        fn into_any(self: Box<Self>) -> Box<dyn Any + Send + Sync> {
            self
        }
    }

    fn with_stub_kernel<T>(run: impl FnOnce() -> T) -> T {
        crate::kernel_services::init();
        <MemoryManager>::ensure_test_memory();
        let scheduler = add_created_task("[T] syscall-scheduler");
        let caller = add_created_task("[T] syscall-caller");
        install_stub_kernel(scheduler, Some(caller), false, false);
        let result = run();
        uninstall_stub_kernel();
        result
    }

    fn register_future(future: impl Future + Send + Sync + 'static) -> FutureHandle {
        services()
            .future_registry
            .borrow_mut()
            .register(Box::new(future), FutureOwner::Kernel)
            .unwrap()
    }

    fn stale_handle() -> FutureHandle {
        let handle = register_future(CompletedFuture { owner: kernel().execution_state.current_task() });
        services().future_registry.borrow_mut().consume(handle).unwrap();
        handle
    }

    fn create_waitset() -> usize {
        handle_syscall(SyscallNum::WaitsetCreate as usize, 0, 0, 0, 0)
    }

    const NOT_A_TOKEN: usize = system::error::ERROR_BIT | 1;
    const SHAPED_BUT_ABSENT: usize = 0x7FFF_FFFF;

    #[test]
    fn unknown_syscall_number_returns_zero() {
        assert_eq!(handle_syscall(0xFFFF_FFFF, 0, 0, 0, 0), 0);
    }

    #[test]
    fn domain_maps_every_syscall_number_once() {
        for num in [
            SyscallNum::WaitFuture,
            SyscallNum::IsFutureCompleted,
            SyscallNum::WaitsetCreate,
            SyscallNum::WaitsetAttach,
            SyscallNum::WaitsetDetach,
            SyscallNum::WaitsetWait,
            SyscallNum::WaitsetDrop,
            SyscallNum::TimerStart,
            SyscallNum::FutexWait,
            SyscallNum::FutexWake,
            SyscallNum::FutureCancel,
        ] {
            assert_eq!(domain(num), Domain::Futures, "{num:?}");
        }
        for num in [
            SyscallNum::Print,
            SyscallNum::Now,
            SyscallNum::Spawn,
            SyscallNum::Yield,
            SyscallNum::Exit,
            SyscallNum::LoadElf,
            SyscallNum::Kill,
        ] {
            assert_eq!(domain(num), Domain::Process, "{num:?}");
        }
        for num in [SyscallNum::Alloc, SyscallNum::Dealloc] {
            assert_eq!(domain(num), Domain::Memory, "{num:?}");
        }
        for num in [
            SyscallNum::IpcConnect,
            SyscallNum::IpcDisconnect,
            SyscallNum::IpcBind,
            SyscallNum::IpcSendMessage,
            SyscallNum::IpcReceiveMessage,
            SyscallNum::IpcAcceptMessage,
            SyscallNum::IpcDataWrite,
            SyscallNum::IpcDataRead,
            SyscallNum::IpcDataRelease,
            SyscallNum::IpcListClasses,
            SyscallNum::IpcListServices,
        ] {
            assert_eq!(domain(num), Domain::Ipc, "{num:?}");
        }
        for num in [SyscallNum::RomMap, SyscallNum::RomRelease] {
            assert_eq!(domain(num), Domain::Rom, "{num:?}");
        }
        for num in [
            SyscallNum::PortIn,
            SyscallNum::PortOut,
            SyscallNum::PortInBlock,
            SyscallNum::PortOutBlock,
            SyscallNum::IrqSubscribe,
            SyscallNum::IrqClear,
        ] {
            assert_eq!(domain(num), Domain::Port, "{num:?}");
        }
        for num in [SyscallNum::IoAcquire, SyscallNum::IoRelease] {
            assert_eq!(domain(num), Domain::Io, "{num:?}");
        }
    }

    #[test]
    fn now_returns_the_cpu_clock() {
        with_stub_kernel(|| {
            assert_eq!(handle_syscall(SyscallNum::Now as usize, 0, 0, 0, 0), kernel().get_system_time() as usize);
        });
    }

    #[test]
    fn alloc_then_dealloc_moves_group_bytes_out_and_back() {
        with_stub_kernel(|| {
            let caller = kernel().execution_state.current_task();
            let group = services().task_manager.borrow().get_group(caller).unwrap();
            let before = services().memory_manager.group_bytes(group);
            let pointer = handle_syscall(SyscallNum::Alloc as usize, 64, 8, 0, 0);
            assert_ne!(pointer, 0);
            assert!(services().memory_manager.group_bytes(group) > before);
            assert_eq!(handle_syscall(SyscallNum::Dealloc as usize, pointer, 64, 8, 0), 0);
            assert_eq!(services().memory_manager.group_bytes(group), before);
        });
    }

    #[test]
    fn the_group_sweep_frees_a_block_the_alloc_syscall_handed_out() {
        with_stub_kernel(|| {
            let caller = kernel().execution_state.current_task();
            let group = services().task_manager.borrow().get_group(caller).unwrap();
            let before = services().memory_manager.group_bytes(group);
            let pointer = handle_syscall(SyscallNum::Alloc as usize, 64, 8, 0, 0);
            assert_ne!(pointer, 0);
            assert!(services().memory_manager.group_bytes(group) > before);
            unsafe { services().memory_manager.sweep(group) };
            assert_eq!(
                services().memory_manager.group_bytes(group),
                before,
                "the sweep frees the heap block and spares the caller's stack"
            );
        });
    }

    #[test]
    fn alloc_with_malformed_layout_returns_zero() {
        with_stub_kernel(|| {
            assert_eq!(handle_syscall(SyscallNum::Alloc as usize, 64, 3, 0, 0), 0);
            assert_eq!(handle_syscall(SyscallNum::Alloc as usize, 64, 0, 0, 0), 0);
        });
    }

    #[test]
    fn dealloc_with_malformed_layout_returns_zero_without_freeing() {
        with_stub_kernel(|| {
            assert_eq!(handle_syscall(SyscallNum::Dealloc as usize, 0x8000, 64, 3, 0), 0);
        });
    }

    #[test]
    fn dealloc_of_address_zero_is_reported_and_frees_nothing() {
        with_stub_kernel(|| {
            let caller = kernel().execution_state.current_task();
            let group = services().task_manager.borrow().get_group(caller).unwrap();
            let bytes_before = services().memory_manager.group_bytes(group);
            let reports_before = BAD_FREE_COUNT.load(Ordering::Relaxed);
            assert_eq!(handle_syscall(SyscallNum::Dealloc as usize, 0, 64, 8, 0), 0);
            assert_eq!(
                services().memory_manager.group_bytes(group),
                bytes_before,
                "the null free releases no block"
            );
            assert_eq!(
                BAD_FREE_COUNT.load(Ordering::Relaxed),
                reports_before + 1,
                "the null free reaches the BAD-FREE counter"
            );
        });
    }

    #[test]
    fn dealloc_of_kernel_text_currently_answers_zero() {
        with_stub_kernel(|| {
            let caller = kernel().execution_state.current_task();
            let group = services().task_manager.borrow().get_group(caller).unwrap();
            let bytes_before = services().memory_manager.group_bytes(group);
            let reports_before = BAD_FREE_COUNT.load(Ordering::Relaxed);
            assert_eq!(
                handle_syscall(SyscallNum::Dealloc as usize, 0xFFFF_8000_0010_0000, 64, 8, 0),
                0
            );
            assert_eq!(
                services().memory_manager.group_bytes(group),
                bytes_before,
                "the outside-region kernel address releases no group block"
            );
            assert_eq!(
                BAD_FREE_COUNT.load(Ordering::Relaxed),
                reports_before + 1,
                "the allocator rejects the outside-region free"
            );
        });
    }

    #[test]
    fn is_future_completed_with_untokenized_handle_returns_zero() {
        assert_eq!(handle_syscall(SyscallNum::IsFutureCompleted as usize, NOT_A_TOKEN, 0, 0, 0), 0);
    }

    #[test]
    fn is_future_completed_of_an_absent_handle_reads_completed() {
        with_stub_kernel(|| {
            let stale = stale_handle();
            assert_eq!(handle_syscall(SyscallNum::IsFutureCompleted as usize, stale.pack(), 0, 0, 0), 1);
        });
    }

    #[test]
    fn is_future_completed_reads_a_live_future_then_its_completion() {
        with_stub_kernel(|| {
            let handle = register_future(TimeFuture::owned_by(kernel().execution_state.current_task()));
            assert_eq!(handle_syscall(SyscallNum::IsFutureCompleted as usize, handle.pack(), 0, 0, 0), 0);
            services().future_registry.borrow_mut().borrow_mut(handle).unwrap().complete();
            assert_eq!(handle_syscall(SyscallNum::IsFutureCompleted as usize, handle.pack(), 0, 0, 0), 1);
            services().future_registry.borrow_mut().consume(handle).unwrap();
        });
    }

    #[test]
    fn wait_future_with_untokenized_handle_returns_zero() {
        assert_eq!(handle_syscall(SyscallNum::WaitFuture as usize, NOT_A_TOKEN, 0, 0, 0), 0);
    }

    #[test]
    fn wait_future_on_a_waitset_returns_leaf_required() {
        with_stub_kernel(|| {
            let set = create_waitset();
            assert_eq!(
                handle_syscall(SyscallNum::WaitFuture as usize, set, 0, 0, 0),
                ErrorCode::WaitsetLeafRequired.to_reg()
            );
            handle_syscall(SyscallNum::WaitsetDrop as usize, set, 0, 0, 0);
        });
    }

    #[test]
    fn wait_future_of_a_completed_plain_future_returns_zero() {
        with_stub_kernel(|| {
            let handle = register_future(CompletedFuture { owner: kernel().execution_state.current_task() });
            assert_eq!(handle_syscall(SyscallNum::WaitFuture as usize, handle.pack(), 0, 0, 0), 0);
        });
    }

    #[test]
    fn waitset_create_returns_a_packed_waitset_handle() {
        with_stub_kernel(|| {
            let packed = create_waitset();
            let handle = FutureHandle::from_packed(packed).expect("created waitset answers with a handle");
            assert!(services().future_registry.borrow_mut().is_waitset(handle));
            handle_syscall(SyscallNum::WaitsetDrop as usize, packed, 0, 0, 0);
        });
    }

    #[test]
    fn waitset_attach_checks_the_child_before_the_parent() {
        with_stub_kernel(|| {
            let set = FutureHandle::from_packed(create_waitset()).unwrap();
            let child = register_future(TimeFuture::owned_by(kernel().execution_state.current_task()));
            assert_eq!(
                handle_syscall(SyscallNum::WaitsetAttach as usize, SHAPED_BUT_ABSENT, child.pack(), 0, 0),
                ErrorCode::WaitsetNotFound.to_reg()
            );
            assert_eq!(
                handle_syscall(SyscallNum::WaitsetAttach as usize, set.pack(), NOT_A_TOKEN, 0, 0),
                ErrorCode::WaitsetChildInvalid.to_reg()
            );
            assert_eq!(
                handle_syscall(SyscallNum::WaitsetAttach as usize, set.pack(), SHAPED_BUT_ABSENT, 0, 0),
                ErrorCode::WaitsetChildInvalid.to_reg()
            );
            handle_syscall(SyscallNum::WaitsetDrop as usize, set.pack(), 0, 0, 0);
            services().future_registry.borrow_mut().consume(child).unwrap();
        });
    }

    #[test]
    fn waitset_forbids_a_waitset_as_child() {
        with_stub_kernel(|| {
            let parent = FutureHandle::from_packed(create_waitset()).unwrap();
            let child = FutureHandle::from_packed(create_waitset()).unwrap();
            assert_eq!(
                handle_syscall(SyscallNum::WaitsetAttach as usize, parent.pack(), child.pack(), 0, 0),
                ErrorCode::WaitsetNestingForbidden.to_reg()
            );
            handle_syscall(SyscallNum::WaitsetDrop as usize, parent.pack(), 0, 0, 0);
            handle_syscall(SyscallNum::WaitsetDrop as usize, child.pack(), 0, 0, 0);
        });
    }

    #[test]
    fn waitset_attach_then_detach_round_trips() {
        with_stub_kernel(|| {
            let set = FutureHandle::from_packed(create_waitset()).unwrap();
            let child = register_future(TimeFuture::owned_by(kernel().execution_state.current_task()));
            assert_eq!(
                handle_syscall(SyscallNum::WaitsetAttach as usize, set.pack(), child.pack(), 7, 0),
                0
            );
            assert_eq!(
                handle_syscall(SyscallNum::WaitsetAttach as usize, set.pack(), child.pack(), 7, 0),
                ErrorCode::WaitsetChildInvalid.to_reg()
            );
            assert_eq!(handle_syscall(SyscallNum::WaitsetDetach as usize, set.pack(), child.pack(), 0, 0), 0);
            assert_eq!(
                handle_syscall(SyscallNum::WaitsetDetach as usize, set.pack(), child.pack(), 0, 0),
                ErrorCode::WaitsetChildInvalid.to_reg()
            );
            handle_syscall(SyscallNum::WaitsetDrop as usize, set.pack(), 0, 0, 0);
            services().future_registry.borrow_mut().consume(child).unwrap();
        });
    }

    #[test]
    fn waitset_drop_answers_zero_for_unknown_and_untokenized_handles() {
        with_stub_kernel(|| {
            assert_eq!(handle_syscall(SyscallNum::WaitsetDrop as usize, SHAPED_BUT_ABSENT, 0, 0, 0), 0);
            assert_eq!(handle_syscall(SyscallNum::WaitsetDrop as usize, NOT_A_TOKEN, 0, 0, 0), 0);
        });
    }

    #[test]
    fn waitset_drop_invalidates_the_set_for_later_attaches() {
        with_stub_kernel(|| {
            let set = FutureHandle::from_packed(create_waitset()).unwrap();
            let child = register_future(TimeFuture::owned_by(kernel().execution_state.current_task()));
            assert_eq!(handle_syscall(SyscallNum::WaitsetDrop as usize, set.pack(), 0, 0, 0), 0);
            assert_eq!(
                handle_syscall(SyscallNum::WaitsetAttach as usize, set.pack(), child.pack(), 0, 0),
                ErrorCode::WaitsetNotFound.to_reg()
            );
            services().future_registry.borrow_mut().consume(child).unwrap();
        });
    }

    #[test]
    fn kill_with_untokenized_handle_returns_target_terminated() {
        assert_eq!(
            handle_syscall(SyscallNum::Kill as usize, NOT_A_TOKEN, 0, 0, 0),
            ErrorCode::TaskKillTargetTerminated.to_reg()
        );
    }

    #[test]
    fn kill_of_an_absent_completion_returns_target_terminated() {
        with_stub_kernel(|| {
            let stale = stale_handle();
            assert_eq!(
                handle_syscall(SyscallNum::Kill as usize, stale.pack(), 0, 0, 0),
                ErrorCode::TaskKillTargetTerminated.to_reg()
            );
        });
    }

    #[test]
    fn load_elf_with_a_null_elf_cell_returns_max() {
        assert_eq!(handle_syscall(SyscallNum::LoadElf as usize, 0, 0, 0, 0), u64::MAX as usize);
    }

    #[test]
    fn port_in_without_a_grant_returns_access_denied() {
        with_stub_kernel(|| {
            let mut out: u32 = 0;
            assert_eq!(
                handle_syscall(SyscallNum::PortIn as usize, 0x3F8, 1, &mut out as *mut u32 as usize, 0),
                ErrorCode::IoAccessDenied.to_reg()
            );
        });
    }

    #[test]
    fn port_out_with_a_bad_width_is_refused_before_the_write() {
        with_stub_kernel(|| {
            assert_eq!(
                handle_syscall(SyscallNum::PortOut as usize, 0x3F8, 0x55, 3, 0),
                ErrorCode::IoRequestInvalid.to_reg()
            );
        });
    }

    #[test]
    fn io_acquire_outside_the_pool_answers_not_in_pool() {
        with_stub_kernel(|| {
            let mut out: system::io::IoGrant = system::io::IoGrant { base: 0, space: 0 };
            assert_eq!(
                handle_syscall(
                    SyscallNum::IoAcquire as usize,
                    0x1000_0000,
                    0x100,
                    &mut out as *mut system::io::IoGrant as usize,
                    0,
                ),
                ErrorCode::IoRangeNotInPool.to_reg()
            );
        });
    }

    #[test]
    fn io_release_of_a_pooled_range_nobody_holds_is_denied() {
        with_stub_kernel(|| {
            assert_eq!(
                handle_syscall(SyscallNum::IoRelease as usize, 0x620, 0x10, 0, 0),
                ErrorCode::IoAccessDenied.to_reg()
            );
        });
    }

    #[test]
    fn io_acquire_with_a_null_out_pointer_is_invalid() {
        with_stub_kernel(|| {
            assert_eq!(
                handle_syscall(SyscallNum::IoAcquire as usize, 0x620, 0x10, 0, 0),
                ErrorCode::IoRequestInvalid.to_reg()
            );
        });
    }
}
