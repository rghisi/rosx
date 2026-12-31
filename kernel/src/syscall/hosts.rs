use crate::elf::ElfError;
use crate::future::futex::{FutexFuture, FutexKey};
use crate::future::waitset::{AttachError, WaitsetFuture};
use crate::future::{Future, FutureOwner};
use crate::handle::{FutureHandle, IpcBindingHandle, IpcConnectionHandle, IpcDataHandle};
use crate::irq_guard::IrqCell;
use crate::kernel::CancelError;
use crate::kernel::kernel;
use crate::kernel_services::services;
use crate::lifecycle::KillError;
use crate::memory::free_list_allocator::report_null_free;
use crate::platform::portio::PortWidth;
use crate::task::GroupId;
use alloc::string::String;
use alloc::vec::Vec;
use super::futures::FuturesHost;
use super::ipc::IpcHost;
use super::io::IoHost;
use super::memory::MemoryHost;
use super::port::PortHost;
use super::process::ProcessHost;
use super::rom::RomHost;
use super::user_memory::UserAddr;
use alloc::boxed::Box;
use core::alloc::Layout;
use core::ptr::NonNull;
use system::error::ErrorCode;
use system::io::IoGrant;
use system::ipc::Message;
use system::ipc_registry::{
    IPC_OWNER_KERNEL, IPC_SERVICE_STATE_BOUND, IPC_SERVICE_STATE_KERNEL, IpcServiceRecord,
    encode_class_list, encode_service_list,
};
use system::rom::RomRef;
use system::waitset::WaitEvent;

pub(crate) fn current_group_owner() -> FutureOwner {
    let caller = kernel().execution_state.current_task();
    services()
        .task_manager
        .borrow()
        .get_group(caller)
        .map(FutureOwner::Group)
        .unwrap_or(FutureOwner::Kernel)
}

pub(crate) struct KernelFuturesHost;

impl FuturesHost for KernelFuturesHost {
    fn is_waitset(&self, handle: FutureHandle) -> bool {
        services().future_registry.borrow_mut().is_waitset(handle)
    }

    fn wait_future(&self, handle: FutureHandle) -> Result<Box<dyn Future + Send + Sync>, ()> {
        kernel().wait_future(handle).map_err(|_| ())
    }

    fn is_completed(&self, handle: FutureHandle) -> bool {
        kernel().is_future_completed(handle)
    }

    fn wait_waitset(&self, set: FutureHandle) -> Result<WaitEvent, ()> {
        kernel().wait_waitset(set).map_err(|_| ())
    }

    fn create_waitset(&self) -> Option<FutureHandle> {
        let caller = kernel().execution_state.current_task();
        services()
            .future_registry
            .borrow_mut()
            .register(Box::new(WaitsetFuture::owned_by(caller)), current_group_owner())
    }

    fn attach(&self, set: FutureHandle, child: FutureHandle, tag: u32) -> Result<(), AttachError> {
        services().future_registry.borrow_mut().attach(set, child, tag)
    }

    fn detach(&self, set: FutureHandle, child: FutureHandle) -> Result<(), AttachError> {
        services().future_registry.borrow_mut().detach(set, child)
    }

    fn drop_waitset(&self, set: FutureHandle) {
        services().future_registry.borrow_mut().drop_waitset(set);
    }

    fn timer_start(&self, millis: u64) -> Option<FutureHandle> {
        kernel().timer_start(millis, current_group_owner())
    }

    fn futex_wait(&self, at: UserAddr) -> Option<FutureHandle> {
        let caller = kernel().execution_state.current_task();
        let owner = current_group_owner();
        let key = FutexKey::new(owner, at.0);
        services()
            .future_registry
            .borrow_mut()
            .register_futex(FutexFuture::owned_by(caller), owner, key)
    }

    fn futex_wake(&self, at: UserAddr, count: usize) -> usize {
        services()
            .future_registry
            .borrow_mut()
            .futex_wake(current_group_owner(), at.0, count)
    }

    fn cancel(&self, handle: FutureHandle) -> Result<(), CancelError> {
        kernel().cancel_future(handle)
    }
}

pub(crate) struct KernelMemoryHost;

impl MemoryHost for KernelMemoryHost {
    fn alloc_for_caller_group(&self, layout: Layout) -> usize {
        let caller = kernel().execution_state.current_task();
        let Some(group) = services().task_manager.borrow().get_group(caller) else {
            return 0;
        };
        crate::kernel::kernel()
            .task_factory
            .memory()
            .allocate_heap(layout, group)
            .map_or(0, |block| block.as_ptr() as usize)
    }

    /// A non-null pointer and layout the allocator handed out; the allocator
    /// matches the pointer against its ledger. A null pointer is reported here
    /// and frees nothing. See docs/rationale/group-stamped-program-memory.md.
    fn dealloc_owned(&self, ptr: usize, layout: Layout) {
        let Some(block) = NonNull::new(ptr as *mut u8) else {
            report_null_free(layout.size());
            return;
        };
        unsafe { crate::kernel::kernel().task_factory.memory().release(block, layout) };
    }
}

fn caller_group() -> Option<GroupId> {
    match current_group_owner() {
        FutureOwner::Group(group) => Some(group),
        _ => None,
    }
}

pub(crate) struct KernelRomHost;

impl RomHost for KernelRomHost {
    fn map(&self) -> Result<RomRef, ErrorCode> {
        match caller_group() {
            Some(group) => crate::rom::map(group),
            None => Err(ErrorCode::RomNotOwner),
        }
    }

    fn release(&self) -> Result<usize, ErrorCode> {
        match caller_group() {
            Some(group) => crate::rom::release(group),
            None => Err(ErrorCode::RomNotOwner),
        }
    }
}

pub(crate) struct KernelPortHost;
impl PortHost for KernelPortHost {
    fn authorize_single(&self, raw_port: usize, raw_width: usize) -> Result<(u16, PortWidth), ErrorCode> {
        let task = kernel().execution_state.current_task();
        kernel().ports.io.authorize_single(task, raw_port, raw_width)
    }

    fn authorize_block(&self, raw_port: usize, raw_count: usize) -> Result<(u16, usize), ErrorCode> {
        let task = kernel().execution_state.current_task();
        kernel().ports.io.authorize_block(task, raw_port, raw_count)
    }

    fn read(&self, port: u16, width: PortWidth) -> u32 {
        kernel().ports.bus.read(port, width)
    }

    fn write(&self, port: u16, value: u32, width: PortWidth) {
        kernel().ports.bus.write(port, value, width);
    }

    fn read_words(&self, port: u16, destination: &mut [u16]) {
        kernel().ports.bus.read_words(port, destination);
    }

    fn write_words(&self, port: u16, source: &[u16]) {
        kernel().ports.bus.write_words(port, source);
    }

    fn irq_subscribe(&self, raw_irq: usize) -> Result<(), ErrorCode> {
        crate::platform::interrupt::subscribe(raw_irq as u32).map_err(|error| match error {
            crate::platform::interrupt::InterruptError::InvalidIrq => ErrorCode::IrqRequestInvalid,
            crate::platform::interrupt::InterruptError::Unsupported => ErrorCode::IrqControllerUnavailable,
        })
    }

    fn irq_clear(&self, raw_irq: usize) -> Result<(), ErrorCode> {
        crate::platform::interrupt::clear(raw_irq as u32).map_err(|error| match error {
            crate::platform::interrupt::InterruptError::InvalidIrq => ErrorCode::IrqRequestInvalid,
            crate::platform::interrupt::InterruptError::Unsupported => ErrorCode::IrqControllerUnavailable,
        })
    }
}

pub(crate) struct KernelIoHost;

impl IoHost for KernelIoHost {
    fn acquire(&self, raw_base: usize, raw_len: usize) -> Result<IoGrant, ErrorCode> {
        let task = kernel().execution_state.current_task();
        kernel().ports.io.acquire(task, raw_base, raw_len).map(|grant| IoGrant {
            base: grant.base,
            space: match grant.space {
                crate::platform::io::IoSpace::Port => system::io::IoSpace::Port,
                crate::platform::io::IoSpace::Memory => system::io::IoSpace::Memory,
            } as usize,
        })
    }

    fn release(&self, raw_base: usize, raw_len: usize) -> Result<(), ErrorCode> {
        let task = kernel().execution_state.current_task();
        kernel().ports.io.release(task, raw_base, raw_len)
    }
}

static IPC_LIST_SECTION: IrqCell = IrqCell::new("ipc_list");

pub(crate) struct KernelIpcHost;

impl IpcHost for KernelIpcHost {
    fn connect(&self, service: &str) -> Result<IpcConnectionHandle, ErrorCode> {
        services().ipc_manager.borrow_mut().connect(service, kernel().execution_state.current_task()).map_err(ErrorCode::from)
    }

    fn disconnect(&self, connection: IpcConnectionHandle) {
        services().ipc_manager.borrow_mut().disconnect(connection);
    }

    fn bind(&self, service: &str) -> Result<IpcBindingHandle, ErrorCode> {
        services().ipc_manager.borrow_mut().bind_service(service, caller_group()).map_err(ErrorCode::from)
    }

    fn send_message(&self, envelope: &Message) -> Result<(), ErrorCode> {
        services().ipc_manager.borrow_mut().send_message(kernel().execution_state.current_task(), envelope).map_err(ErrorCode::from)
    }

    fn receive(&self, connection: IpcConnectionHandle) -> Option<FutureHandle> {
        services()
            .ipc_manager
            .borrow_mut()
            .receive_message_async(connection, current_group_owner(), kernel().execution_state.current_task())
    }

    fn accept(&self, binding: IpcBindingHandle) -> Option<FutureHandle> {
        services()
            .ipc_manager
            .borrow_mut()
            .accept_message_async(binding, current_group_owner(), kernel().execution_state.current_task())
    }

    fn write_data(&self, connection: IpcConnectionHandle, payload: &[u8]) -> Result<IpcDataHandle, ErrorCode> {
        services()
            .ipc_manager
            .borrow_mut()
            .write_data(kernel().execution_state.current_task(), connection, payload)
            .map_err(ErrorCode::from)
    }

    fn read_data(&self, token: IpcDataHandle, destination: &mut [u8]) -> Result<usize, ErrorCode> {
        services()
            .ipc_manager
            .borrow_mut()
            .read_data(kernel().execution_state.current_task(), token, destination)
            .map_err(ErrorCode::from)
    }

    fn release_data(&self, token: IpcDataHandle) -> Result<(), ErrorCode> {
        services()
            .ipc_manager
            .borrow_mut()
            .release_data(kernel().execution_state.current_task(), token)
            .map_err(ErrorCode::from)
    }

    fn list_classes(&self, buffer: &mut [u8]) -> usize {
        let classes = services().ipc_manager.borrow().list_classes();
        match encode_class_list(&classes, buffer) {
            Some(needed) => needed,
            None => ErrorCode::Unknown.to_reg(),
        }
    }

    fn list_services(&self, class: &str, buffer: &mut [u8]) -> usize {
        let rows = {
            let _section = IPC_LIST_SECTION.acquire();
            let task_manager = services().task_manager.borrow();
            services().ipc_manager.borrow().list_services(&task_manager, class)
        };
        let link_slots: Vec<Vec<&str>> = rows
            .iter()
            .map(|row| row.links.iter().map(String::as_str).collect())
            .collect();
        let records: Vec<IpcServiceRecord<'_>> = rows
            .iter()
            .zip(&link_slots)
            .map(|(row, links)| IpcServiceRecord {
                path: &row.path,
                owner: row.owner.map_or(IPC_OWNER_KERNEL, |group| group.value() as u32),
                state: if row.owner.is_none() {
                    IPC_SERVICE_STATE_KERNEL
                } else {
                    IPC_SERVICE_STATE_BOUND
                },
                links,
            })
            .collect();
        match encode_service_list(&records, buffer) {
            Some(needed) => needed,
            None => ErrorCode::Unknown.to_reg(),
        }
    }
}

pub(crate) struct KernelProcessHost;

impl ProcessHost for KernelProcessHost {
    fn print(&self, text: &str) {
        crate::platform::output::print(format_args!("{text}"));
    }

    fn now(&self) -> u64 {
        kernel().get_system_time()
    }

    fn spawn(&self, entry: usize, argument: usize) -> Option<FutureHandle> {
        let caller = kernel().execution_state.current_task();
        let caller_group = services().task_manager.borrow().get_group(caller);
        caller_group.and_then(|group| {
            let task = kernel().task_factory.entrypoint(entry, argument, group);
            kernel().schedule(task, FutureOwner::Group(group)).ok()
        })
    }

    fn task_yield(&self) {
        kernel().task_yield();
    }

    fn terminate(&self, status: i32) -> ! {
        kernel().terminate_with_status(status)
    }

    fn load_elf(&self, name: &str, elf: &[u8], arguments_blob: Vec<u8>) -> Result<FutureHandle, ElfError> {
        kernel()
            .load_elf_program(name, elf, arguments_blob, current_group_owner())
            .inspect_err(|error| crate::kprintln!("[ELF] '{name}' rejected: {error:?}"))
    }

    fn kill(&self, completion: FutureHandle) -> Result<(), KillError> {
        kernel().kill_task(completion)
    }
}
