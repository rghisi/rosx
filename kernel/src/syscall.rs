use core::alloc::Layout;
use alloc::boxed::Box;
use alloc::vec::Vec;
use crate::kernel::kernel;
use crate::kernel_services::services;
use crate::platform::output::print;
use system::syscall_numbers::SyscallNum;
use system::error::ErrorCode;
use system::ipc::Message;
use crate::handle::{FutureHandle, IpcConnectionHandle, IpcBindingHandle, IpcDataHandle};
use crate::future::waitset::{AttachError, WaitsetFuture};
use crate::future::FutureOwner;
use crate::memory::free_list_allocator::BlockOwner;
use crate::future::TaskCompletionFuture;
use crate::ipc::message_future::IpcMessageFuture;
use crate::task::{first_argument, new_entrypoint_task, validate_arguments_blob};
use system::waitset::WaitEvent;

/// usrlib's `kernel_box` cells are `Alloc`-syscall blocks: owner-tagged
/// Tier 0 memory. Read the value and free the cell through `dealloc_owned`;
/// dropping it as a `Box` would route a small layout to Tier 1, which never
/// handed the block out. See docs/rationale/kernel-slab-heap.md.
unsafe fn take_kernel_box<T>(addr: usize) -> T {
    let value = unsafe { (addr as *const T).read() };
    unsafe { services().memory_manager.dealloc_owned(addr as *mut u8, Layout::new::<T>()) };
    value
}

pub fn handle_syscall(num: usize, arg1: usize, arg2: usize, arg3: usize) -> usize {
    match SyscallNum::try_from(num) {
        Ok(SyscallNum::Print) => {
            let s = unsafe { core::str::from_utf8_unchecked(core::slice::from_raw_parts(arg1 as *const u8, arg2)) };
            print(format_args!("{}", s));
            0
        }
        Ok(SyscallNum::Sleep) => {
            let millis = arg1 as u64;
            match kernel().sleep(millis, current_group_owner()) {
                Ok(()) => 0,
                Err(_) => ErrorCode::FutureCapacityExhausted.to_reg(),
            }
        }
        Ok(SyscallNum::Now) => kernel().get_system_time() as usize,
        Ok(SyscallNum::Spawn) => {
            let caller = kernel().execution_state.current_task();
            let caller_group = services().task_manager.borrow().get_group(caller);
            match caller_group
                .and_then(|group| {
                    kernel()
                        .schedule(new_entrypoint_task(arg1, group), FutureOwner::Group(group))
                        .ok()
                })
            {
                Some(handle) => handle.pack(),
                None => u64::MAX as usize,
            }
        }
        Ok(SyscallNum::Yield) => {
            kernel().task_yield();
            0
        }
        Ok(SyscallNum::Exit) => match system::exit::status_for_exit_request(arg1 as u32) {
            Some(status) => kernel().terminate_with_status(status),
            None => ErrorCode::ExitCodeOutOfRange.to_reg(),
        },
        Ok(SyscallNum::WaitFuture) => {
            let Some(handle) = FutureHandle::from_packed(arg1 as usize) else { return 0 };
            if services().future_registry.borrow_mut().is_waitset(handle) {
                return ErrorCode::WaitsetLeafRequired.to_reg();
            }
            let out_ptr = arg2;
            let Ok(future) = kernel().wait_future(handle) else {
                return ErrorCode::FutureAlreadyConsumed.to_reg();
            };
            if let Some(ipc) = future.as_any().downcast_ref::<IpcMessageFuture>() {
                return match ipc.result() {
                    Ok(message) if out_ptr != 0 => { unsafe { core::ptr::write(out_ptr as *mut Message, message) }; 0 }
                    Ok(_) => 0,
                    Err(e) => ErrorCode::from(e).to_reg(),
                };
            }
            if let Some(completion) = future.as_any().downcast_ref::<TaskCompletionFuture>() {
                if out_ptr != 0 {
                    unsafe { core::ptr::write(out_ptr as *mut i32, completion.status()) };
                }
            }
            0
        }
        Ok(SyscallNum::IsFutureCompleted) => {
            let Some(handle) = FutureHandle::from_packed(arg1 as usize) else { return 0 };
            if kernel().is_future_completed(handle) { 1 } else { 0 }
        }
        Ok(SyscallNum::Alloc) => {
            let Ok(layout) = Layout::from_size_align(arg1, arg2) else { return 0 };
            let caller = kernel().execution_state.current_task();
            let Some(group) = services().task_manager.borrow().get_group(caller) else {
                return 0;
            };
            (unsafe {
                services()
                    .memory_manager
                    .alloc_with_owner(layout, BlockOwner::Group(group.value()))
            }) as usize
        }
        Ok(SyscallNum::Dealloc) => {
            let Ok(layout) = Layout::from_size_align(arg2, arg3) else { return 0 };
            unsafe { services().memory_manager.dealloc_owned(arg1 as *mut u8, layout) };
            0
        }
        Ok(SyscallNum::LoadElf) => {
            if arg1 == 0 { return u64::MAX as usize; }
            let elf_bytes: &[u8] = unsafe { take_kernel_box(arg1) };
            if arg3 > system::args::MAX_ARGUMENT_BYTES { return ErrorCode::ElfArgumentLimitExceeded.to_reg(); }
            if arg2 == 0 || arg3 == 0 { return ErrorCode::ElfArgumentBlobMalformed.to_reg(); }
            let blob = unsafe { core::slice::from_raw_parts(arg2 as *const u8, arg3) };
            if let Err(code) = validate_arguments_blob(blob) { return code.to_reg(); }
            let Some(name) = first_argument(blob) else {
                return ErrorCode::ElfArgumentBlobMalformed.to_reg();
            };
            match kernel().load_elf_program(name, elf_bytes, Vec::from(blob), current_group_owner()) {
                Ok(handle) => handle.pack(),
                Err(error) => {
                    crate::kprintln!("[ELF] '{name}' rejected: {error:?}");
                    u64::MAX as usize
                }
            }
        }
        Ok(SyscallNum::IpcConnect) => {
            let service: &str = unsafe { take_kernel_box(arg1) };
            match services().ipc_manager.borrow_mut().connect(service, kernel().execution_state.current_task()) {
                Ok(handle) => handle.pack(),
                Err(e) => ErrorCode::from(e).to_reg(),
            }
        }
        Ok(SyscallNum::IpcDisconnect) => {
            if let Some(connection_handle) = IpcConnectionHandle::from_packed(arg1) {
                services().ipc_manager.borrow_mut().disconnect(connection_handle);
            }
            0usize
        }
        Ok(SyscallNum::IpcBind) => {
            let service: &str = unsafe { take_kernel_box(arg1) };
            match services().ipc_manager.borrow_mut().bind_service(service) {
                Ok(handle) => handle.pack(),
                Err(e) => ErrorCode::from(e).to_reg(),
            }
        }
        Ok(SyscallNum::IpcSendMessage) => {
            let envelope = unsafe { &*(arg1 as *const Message) };
            match services().ipc_manager.borrow_mut().send_message(kernel().execution_state.current_task(), envelope) {
                Ok(()) => 0,
                Err(e) => ErrorCode::from(e).to_reg(),
            }
        }
        Ok(SyscallNum::IpcReceiveMessage) => match IpcConnectionHandle::from_packed(arg1) {
            Some(connection_handle) => {
                let caller = kernel().execution_state.current_task();
                match services()
                    .ipc_manager
                    .borrow_mut()
                    .receive_message_async(connection_handle, current_group_owner(), caller)
                {
                    Some(handle) => handle.pack(),
                    None => ErrorCode::FutureCapacityExhausted.to_reg(),
                }
            }
            None => ErrorCode::Unknown.to_reg(),
        },
        Ok(SyscallNum::IpcAcceptMessage) => match IpcBindingHandle::from_packed(arg1) {
            Some(binding_handle) => {
                let caller = kernel().execution_state.current_task();
                match services()
                    .ipc_manager
                    .borrow_mut()
                    .accept_message_async(binding_handle, current_group_owner(), caller)
                {
                    Some(handle) => handle.pack(),
                    None => ErrorCode::FutureCapacityExhausted.to_reg(),
                }
            }
            None => ErrorCode::Unknown.to_reg(),
        },
        Ok(SyscallNum::IpcDataWrite) => {
            let Some(connection) = IpcConnectionHandle::from_packed(arg1) else {
                return ErrorCode::IpcSendConnectionNotFound.to_reg();
            };
            let payload = unsafe { core::slice::from_raw_parts(arg2 as *const u8, arg3) };
            match services().ipc_manager.borrow_mut().write_data(kernel().execution_state.current_task(), connection, payload) {
                Ok(handle) => handle.pack(),
                Err(e) => ErrorCode::from(e).to_reg(),
            }
        }
        Ok(SyscallNum::IpcDataRead) => {
            let Some(token) = IpcDataHandle::from_packed(arg1) else {
                return ErrorCode::IpcDataNotFound.to_reg();
            };
            let dst = unsafe { core::slice::from_raw_parts_mut(arg2 as *mut u8, arg3) };
            match services().ipc_manager.borrow_mut().read_data(kernel().execution_state.current_task(), token, dst) {
                Ok(bytes_copied) => bytes_copied,
                Err(e) => ErrorCode::from(e).to_reg(),
            }
        }
        Ok(SyscallNum::IpcDataRelease) => {
            let Some(token) = IpcDataHandle::from_packed(arg1) else {
                return ErrorCode::IpcDataNotFound.to_reg();
            };
            match services().ipc_manager.borrow_mut().release_data(kernel().execution_state.current_task(), token) {
                Ok(()) => 0,
                Err(e) => ErrorCode::from(e).to_reg(),
            }
        }
        Ok(SyscallNum::RomMap) => match current_group_owner() {
            FutureOwner::Group(group) => match crate::rom::map(group) {
                Ok(view) => {
                    unsafe { (arg1 as *mut system::rom::RomRef).write(view) };
                    0
                }
                Err(error) => error.to_reg(),
            },
            _ => ErrorCode::RomNotOwner.to_reg(),
        },
        Ok(SyscallNum::RomRelease) => match current_group_owner() {
            FutureOwner::Group(group) => match crate::rom::release(group) {
                Ok(bytes) => bytes,
                Err(error) => error.to_reg(),
            },
            _ => ErrorCode::RomNotOwner.to_reg(),
        },
        Ok(SyscallNum::WaitsetCreate) => {
            let caller = kernel().execution_state.current_task();
            match services()
                .future_registry
                .borrow_mut()
                .register(Box::new(WaitsetFuture::owned_by(caller)), current_group_owner())
            {
                Some(handle) => handle.pack(),
                None => ErrorCode::FutureCapacityExhausted.to_reg(),
            }
        }
        Ok(SyscallNum::WaitsetAttach) => {
            let Some(set) = FutureHandle::from_packed(arg1) else { return ErrorCode::WaitsetNotFound.to_reg() };
            let Some(child) = FutureHandle::from_packed(arg2) else { return ErrorCode::WaitsetChildInvalid.to_reg() };
            match services().future_registry.borrow_mut().attach(set, child, arg3 as u32) {
                Ok(()) => 0,
                Err(e) => waitset_attach_error(e).to_reg(),
            }
        }
        Ok(SyscallNum::WaitsetDetach) => {
            let Some(set) = FutureHandle::from_packed(arg1) else { return ErrorCode::WaitsetNotFound.to_reg() };
            let Some(child) = FutureHandle::from_packed(arg2) else { return ErrorCode::WaitsetChildInvalid.to_reg() };
            match services().future_registry.borrow_mut().detach(set, child) {
                Ok(()) => 0,
                Err(e) => waitset_attach_error(e).to_reg(),
            }
        }
        Ok(SyscallNum::WaitsetWait) => {
            let Some(set) = FutureHandle::from_packed(arg1) else { return ErrorCode::WaitsetNotFound.to_reg() };
            let out_ptr = arg2;
            match kernel().wait_waitset(set) {
                Ok(event) => {
                    if out_ptr != 0 {
                        unsafe { core::ptr::write(out_ptr as *mut WaitEvent, event) };
                    }
                    0
                }
                Err(_) => ErrorCode::WaitsetNotFound.to_reg(),
            }
        }
        Ok(SyscallNum::WaitsetDrop) => {
            if let Some(set) = FutureHandle::from_packed(arg1) {
                services().future_registry.borrow_mut().drop_waitset(set);
            }
            0usize
        }
        #[cfg(not(test))]
        Ok(SyscallNum::PortIn) => {
            let task = kernel().execution_state.current_task();
            match crate::platform::portio::authorize_single(task, arg1, arg2) {
                Err(code) => code.to_reg(),
                Ok(_) if arg3 == 0 => ErrorCode::PortRequestInvalid.to_reg(),
                Ok((port, width)) => {
                    let value = kernel().port_io.read(port, width);
                    unsafe { core::ptr::write(arg3 as *mut u32, value) };
                    0
                }
            }
        }
        #[cfg(not(test))]
        Ok(SyscallNum::PortOut) => {
            let task = kernel().execution_state.current_task();
            match crate::platform::portio::authorize_single(task, arg1, arg3) {
                Err(code) => code.to_reg(),
                Ok((port, width)) => {
                    kernel().port_io.write(port, arg2 as u32, width);
                    0
                }
            }
        }
        #[cfg(not(test))]
        Ok(SyscallNum::PortInBlock) => {
            let task = kernel().execution_state.current_task();
            match crate::platform::portio::authorize_block(task, arg1, arg3) {
                Err(code) => code.to_reg(),
                Ok((port, count)) => {
                    let destination = unsafe { core::slice::from_raw_parts_mut(arg2 as *mut u16, count) };
                    kernel().port_io.read_words(port, destination);
                    0
                }
            }
        }
        #[cfg(not(test))]
        Ok(SyscallNum::PortOutBlock) => {
            let task = kernel().execution_state.current_task();
            match crate::platform::portio::authorize_block(task, arg1, arg3) {
                Err(code) => code.to_reg(),
                Ok((port, count)) => {
                    let source = unsafe { core::slice::from_raw_parts(arg2 as *const u16, count) };
                    kernel().port_io.write_words(port, source);
                    0
                }
            }
        }
        #[cfg(not(test))]
        Ok(SyscallNum::PortAcquire) => {
            let task = kernel().execution_state.current_task();
            let pool = kernel().port_pool;
            match crate::platform::portio::authorize_acquire(task, arg1, arg2, pool) {
                Ok(()) => 0,
                Err(code) => code.to_reg(),
            }
        }
        Ok(SyscallNum::PortRelease) => {
            let task = kernel().execution_state.current_task();
            match crate::platform::portio::authorize_release(task, arg1, arg2) {
                Ok(()) => 0,
                Err(code) => code.to_reg(),
            }
        }
        Ok(SyscallNum::IrqSubscribe) => match crate::platform::interrupt::subscribe(arg1 as u32) {
            Ok(()) => 0,
            Err(crate::platform::interrupt::InterruptError::InvalidIrq) => {
                ErrorCode::IrqRequestInvalid.to_reg()
            }
            Err(crate::platform::interrupt::InterruptError::Unsupported) => {
                ErrorCode::IrqControllerUnavailable.to_reg()
            }
        },
        Ok(SyscallNum::IrqClear) => match crate::platform::interrupt::clear(arg1 as u32) {
            Ok(()) => 0,
            Err(crate::platform::interrupt::InterruptError::InvalidIrq) => {
                ErrorCode::IrqRequestInvalid.to_reg()
            }
            Err(crate::platform::interrupt::InterruptError::Unsupported) => {
                ErrorCode::IrqControllerUnavailable.to_reg()
            }
        },
        Ok(SyscallNum::Kill) => {
            let Some(completion) = FutureHandle::from_packed(arg1) else {
                return ErrorCode::TaskKillTargetTerminated.to_reg();
            };
            match kernel().kill_task(completion) {
                Ok(()) => 0,
                Err(crate::lifecycle::KillError::TargetTerminated) => {
                    ErrorCode::TaskKillTargetTerminated.to_reg()
                }
                Err(crate::lifecycle::KillError::TargetRunning) => {
                    ErrorCode::TaskKillTargetRunning.to_reg()
                }
            }
        }
        #[cfg(test)]
        Ok(_) => 0,
        Err(_) => 0,
    }
}

fn current_group_owner() -> FutureOwner {
    let caller = kernel().execution_state.current_task();
    services()
        .task_manager
        .borrow()
        .get_group(caller)
        .map(FutureOwner::Group)
        .unwrap_or(FutureOwner::Kernel)
}

fn waitset_attach_error(error: AttachError) -> ErrorCode {
    match error {
        AttachError::ParentNotFound => ErrorCode::WaitsetNotFound,
        AttachError::ChildInvalid => ErrorCode::WaitsetChildInvalid,
        AttachError::NestingForbidden => ErrorCode::WaitsetNestingForbidden,
        AttachError::Full => ErrorCode::WaitsetFull,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::future::{Future, TimeFuture};
    use crate::kernel::tests::{add_created_task, install_stub_kernel, uninstall_stub_kernel};
    use crate::memory::memory_manager::MemoryManager;
    use crate::task::TaskHandle;
    use core::any::Any;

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
        handle_syscall(SyscallNum::WaitsetCreate as usize, 0, 0, 0)
    }

    const NOT_A_TOKEN: usize = system::error::ERROR_BIT | 1;
    const SHAPED_BUT_ABSENT: usize = 0x7FFF_FFFF;

    #[test]
    fn unknown_syscall_number_returns_zero() {
        assert_eq!(handle_syscall(0xFFFF_FFFF, 0, 0, 0), 0);
    }

    #[test]
    fn now_returns_the_cpu_clock() {
        with_stub_kernel(|| {
            assert_eq!(handle_syscall(SyscallNum::Now as usize, 0, 0, 0), kernel().get_system_time() as usize);
        });
    }

    #[test]
    fn alloc_then_dealloc_moves_group_bytes_out_and_back() {
        with_stub_kernel(|| {
            let caller = kernel().execution_state.current_task();
            let group = services().task_manager.borrow().get_group(caller).unwrap();
            let before = services().memory_manager.group_bytes(group.value());
            let pointer = handle_syscall(SyscallNum::Alloc as usize, 64, 8, 0);
            assert_ne!(pointer, 0);
            assert!(services().memory_manager.group_bytes(group.value()) > before);
            assert_eq!(handle_syscall(SyscallNum::Dealloc as usize, pointer, 64, 8), 0);
            assert_eq!(services().memory_manager.group_bytes(group.value()), before);
        });
    }

    #[test]
    fn alloc_with_malformed_layout_returns_zero() {
        with_stub_kernel(|| {
            assert_eq!(handle_syscall(SyscallNum::Alloc as usize, 64, 3, 0), 0);
            assert_eq!(handle_syscall(SyscallNum::Alloc as usize, 64, 0, 0), 0);
        });
    }

    #[test]
    fn dealloc_with_malformed_layout_returns_zero_without_freeing() {
        with_stub_kernel(|| {
            assert_eq!(handle_syscall(SyscallNum::Dealloc as usize, 0x8000, 64, 3), 0);
        });
    }

    #[test]
    fn is_future_completed_with_untokenized_handle_returns_zero() {
        assert_eq!(handle_syscall(SyscallNum::IsFutureCompleted as usize, NOT_A_TOKEN, 0, 0), 0);
    }

    #[test]
    fn is_future_completed_of_an_absent_handle_reads_completed() {
        with_stub_kernel(|| {
            let stale = stale_handle();
            assert_eq!(handle_syscall(SyscallNum::IsFutureCompleted as usize, stale.pack(), 0, 0), 1);
        });
    }

    #[test]
    fn is_future_completed_reads_a_live_future_then_its_completion() {
        with_stub_kernel(|| {
            let handle = register_future(TimeFuture::owned_by(kernel().execution_state.current_task()));
            assert_eq!(handle_syscall(SyscallNum::IsFutureCompleted as usize, handle.pack(), 0, 0), 0);
            services().future_registry.borrow_mut().borrow_mut(handle).unwrap().complete();
            assert_eq!(handle_syscall(SyscallNum::IsFutureCompleted as usize, handle.pack(), 0, 0), 1);
            services().future_registry.borrow_mut().consume(handle).unwrap();
        });
    }

    #[test]
    fn wait_future_with_untokenized_handle_returns_zero() {
        assert_eq!(handle_syscall(SyscallNum::WaitFuture as usize, NOT_A_TOKEN, 0, 0), 0);
    }

    #[test]
    fn wait_future_on_a_waitset_returns_leaf_required() {
        with_stub_kernel(|| {
            let set = create_waitset();
            assert_eq!(
                handle_syscall(SyscallNum::WaitFuture as usize, set, 0, 0),
                ErrorCode::WaitsetLeafRequired.to_reg()
            );
            handle_syscall(SyscallNum::WaitsetDrop as usize, set, 0, 0);
        });
    }

    #[test]
    fn wait_future_of_a_completed_plain_future_returns_zero() {
        with_stub_kernel(|| {
            let handle = register_future(CompletedFuture { owner: kernel().execution_state.current_task() });
            assert_eq!(handle_syscall(SyscallNum::WaitFuture as usize, handle.pack(), 0, 0), 0);
        });
    }

    #[test]
    fn waitset_create_returns_a_packed_waitset_handle() {
        with_stub_kernel(|| {
            let packed = create_waitset();
            let handle = FutureHandle::from_packed(packed).expect("created waitset answers with a handle");
            assert!(services().future_registry.borrow_mut().is_waitset(handle));
            handle_syscall(SyscallNum::WaitsetDrop as usize, packed, 0, 0);
        });
    }

    #[test]
    fn waitset_attach_checks_the_child_before_the_parent() {
        with_stub_kernel(|| {
            let set = FutureHandle::from_packed(create_waitset()).unwrap();
            let child = register_future(TimeFuture::owned_by(kernel().execution_state.current_task()));
            assert_eq!(
                handle_syscall(SyscallNum::WaitsetAttach as usize, SHAPED_BUT_ABSENT, child.pack(), 0),
                ErrorCode::WaitsetNotFound.to_reg()
            );
            assert_eq!(
                handle_syscall(SyscallNum::WaitsetAttach as usize, set.pack(), NOT_A_TOKEN, 0),
                ErrorCode::WaitsetChildInvalid.to_reg()
            );
            assert_eq!(
                handle_syscall(SyscallNum::WaitsetAttach as usize, set.pack(), SHAPED_BUT_ABSENT, 0),
                ErrorCode::WaitsetChildInvalid.to_reg()
            );
            handle_syscall(SyscallNum::WaitsetDrop as usize, set.pack(), 0, 0);
            services().future_registry.borrow_mut().consume(child).unwrap();
        });
    }

    #[test]
    fn waitset_forbids_a_waitset_as_child() {
        with_stub_kernel(|| {
            let parent = FutureHandle::from_packed(create_waitset()).unwrap();
            let child = FutureHandle::from_packed(create_waitset()).unwrap();
            assert_eq!(
                handle_syscall(SyscallNum::WaitsetAttach as usize, parent.pack(), child.pack(), 0),
                ErrorCode::WaitsetNestingForbidden.to_reg()
            );
            handle_syscall(SyscallNum::WaitsetDrop as usize, parent.pack(), 0, 0);
            handle_syscall(SyscallNum::WaitsetDrop as usize, child.pack(), 0, 0);
        });
    }

    #[test]
    fn waitset_attach_then_detach_round_trips() {
        with_stub_kernel(|| {
            let set = FutureHandle::from_packed(create_waitset()).unwrap();
            let child = register_future(TimeFuture::owned_by(kernel().execution_state.current_task()));
            assert_eq!(
                handle_syscall(SyscallNum::WaitsetAttach as usize, set.pack(), child.pack(), 7),
                0
            );
            assert_eq!(
                handle_syscall(SyscallNum::WaitsetAttach as usize, set.pack(), child.pack(), 7),
                ErrorCode::WaitsetChildInvalid.to_reg()
            );
            assert_eq!(handle_syscall(SyscallNum::WaitsetDetach as usize, set.pack(), child.pack(), 0), 0);
            assert_eq!(
                handle_syscall(SyscallNum::WaitsetDetach as usize, set.pack(), child.pack(), 0),
                ErrorCode::WaitsetChildInvalid.to_reg()
            );
            handle_syscall(SyscallNum::WaitsetDrop as usize, set.pack(), 0, 0);
            services().future_registry.borrow_mut().consume(child).unwrap();
        });
    }

    #[test]
    fn waitset_drop_answers_zero_for_unknown_and_untokenized_handles() {
        with_stub_kernel(|| {
            assert_eq!(handle_syscall(SyscallNum::WaitsetDrop as usize, SHAPED_BUT_ABSENT, 0, 0), 0);
            assert_eq!(handle_syscall(SyscallNum::WaitsetDrop as usize, NOT_A_TOKEN, 0, 0), 0);
        });
    }

    #[test]
    fn waitset_drop_invalidates_the_set_for_later_attaches() {
        with_stub_kernel(|| {
            let set = FutureHandle::from_packed(create_waitset()).unwrap();
            let child = register_future(TimeFuture::owned_by(kernel().execution_state.current_task()));
            assert_eq!(handle_syscall(SyscallNum::WaitsetDrop as usize, set.pack(), 0, 0), 0);
            assert_eq!(
                handle_syscall(SyscallNum::WaitsetAttach as usize, set.pack(), child.pack(), 0),
                ErrorCode::WaitsetNotFound.to_reg()
            );
            services().future_registry.borrow_mut().consume(child).unwrap();
        });
    }

    #[test]
    fn kill_with_untokenized_handle_returns_target_terminated() {
        assert_eq!(
            handle_syscall(SyscallNum::Kill as usize, NOT_A_TOKEN, 0, 0),
            ErrorCode::TaskKillTargetTerminated.to_reg()
        );
    }

    #[test]
    fn kill_of_an_absent_completion_returns_target_terminated() {
        with_stub_kernel(|| {
            let stale = stale_handle();
            assert_eq!(
                handle_syscall(SyscallNum::Kill as usize, stale.pack(), 0, 0),
                ErrorCode::TaskKillTargetTerminated.to_reg()
            );
        });
    }

    #[test]
    fn load_elf_with_a_null_elf_cell_returns_max() {
        assert_eq!(handle_syscall(SyscallNum::LoadElf as usize, 0, 0, 0), u64::MAX as usize);
    }
}
