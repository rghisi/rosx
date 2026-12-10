use crate::elf::ElfError;
use crate::future::waitset::{AttachError, WaitsetFuture};
use crate::future::{Future, FutureOwner};
use crate::handle::{FutureHandle, IpcBindingHandle, IpcConnectionHandle, IpcDataHandle};
use crate::kernel::kernel;
use crate::kernel_services::services;
use crate::lifecycle::KillError;
use crate::memory::free_list_allocator::BlockOwner;
use crate::memory::free_list_allocator::report_null_free;
use crate::platform::platform::Platform;
use crate::platform::portio::{PortIo, PortWidth};
use crate::ports::driven::ForGroupMemory;
use crate::task::GroupId;
use alloc::vec::Vec;
use super::futures::FuturesHost;
use super::ipc::IpcHost;
use super::memory::MemoryHost;
use super::port::PortHost;
use super::process::ProcessHost;
use super::rom::RomHost;
use alloc::boxed::Box;
use core::alloc::Layout;
use core::marker::PhantomData;
use core::ptr::NonNull;
use system::error::ErrorCode;
use system::ipc::Message;
use system::rom::RomRef;
use system::waitset::WaitEvent;

pub(crate) fn current_group_owner<P: Platform>() -> FutureOwner {
    let caller = kernel::<P>().execution_state.current_task();
    services()
        .task_manager
        .borrow()
        .get_group(caller)
        .map(FutureOwner::Group)
        .unwrap_or(FutureOwner::Kernel)
}

pub(crate) struct KernelFuturesHost<P: Platform> {
    marker: PhantomData<P>,
}

impl<P: Platform> KernelFuturesHost<P> {
    pub(crate) fn new() -> Self {
        KernelFuturesHost { marker: PhantomData }
    }
}

impl<P: Platform> FuturesHost for KernelFuturesHost<P> {
    fn is_waitset(&self, handle: FutureHandle) -> bool {
        services().future_registry.borrow_mut().is_waitset(handle)
    }

    fn wait_future(&self, handle: FutureHandle) -> Result<Box<dyn Future + Send + Sync>, ()> {
        kernel::<P>().wait_future(handle).map_err(|_| ())
    }

    fn is_completed(&self, handle: FutureHandle) -> bool {
        kernel::<P>().is_future_completed(handle)
    }

    fn wait_waitset(&self, set: FutureHandle) -> Result<WaitEvent, ()> {
        kernel::<P>().wait_waitset(set).map_err(|_| ())
    }

    fn create_waitset(&self) -> Option<FutureHandle> {
        let caller = kernel::<P>().execution_state.current_task();
        services()
            .future_registry
            .borrow_mut()
            .register(Box::new(WaitsetFuture::owned_by(caller)), current_group_owner::<P>())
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
}

pub(crate) struct KernelMemoryHost<P: Platform> {
    marker: PhantomData<P>,
}

impl<P: Platform> KernelMemoryHost<P> {
    pub(crate) fn new() -> Self {
        KernelMemoryHost { marker: PhantomData }
    }
}

impl<P: Platform> MemoryHost for KernelMemoryHost<P> {
    fn alloc_for_caller_group(&self, layout: Layout) -> usize {
        let caller = kernel::<P>().execution_state.current_task();
        let Some(group) = services().task_manager.borrow().get_group(caller) else {
            return 0;
        };
        services()
            .memory_manager
            .allocate(layout, BlockOwner::Group(group.value()))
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
        unsafe { services().memory_manager.free_owned(block, layout) };
    }
}

fn caller_group<P: Platform>() -> Option<GroupId> {
    match current_group_owner::<P>() {
        FutureOwner::Group(group) => Some(group),
        _ => None,
    }
}

pub(crate) struct KernelRomHost<P: Platform> {
    marker: PhantomData<P>,
}

impl<P: Platform> KernelRomHost<P> {
    pub(crate) fn new() -> Self {
        KernelRomHost { marker: PhantomData }
    }
}

impl<P: Platform> RomHost for KernelRomHost<P> {
    fn map(&self) -> Result<RomRef, ErrorCode> {
        match caller_group::<P>() {
            Some(group) => crate::rom::map(group),
            None => Err(ErrorCode::RomNotOwner),
        }
    }

    fn release(&self) -> Result<usize, ErrorCode> {
        match caller_group::<P>() {
            Some(group) => crate::rom::release(group),
            None => Err(ErrorCode::RomNotOwner),
        }
    }
}

pub(crate) struct KernelPortHost<P: Platform> {
    marker: PhantomData<P>,
}

impl<P: Platform> KernelPortHost<P> {
    pub(crate) fn new() -> Self {
        KernelPortHost { marker: PhantomData }
    }
}
impl<P: Platform> PortHost for KernelPortHost<P> {
    fn authorize_single(&self, raw_port: usize, raw_width: usize) -> Result<(u16, PortWidth), ErrorCode> {
        let task = kernel::<P>().execution_state.current_task();
        kernel::<P>().ports.authority.authorize_single(task, raw_port, raw_width)
    }

    fn authorize_block(&self, raw_port: usize, raw_count: usize) -> Result<(u16, usize), ErrorCode> {
        let task = kernel::<P>().execution_state.current_task();
        kernel::<P>().ports.authority.authorize_block(task, raw_port, raw_count)
    }

    fn acquire(&self, raw_base: usize, raw_end: usize) -> Result<(), ErrorCode> {
        let task = kernel::<P>().execution_state.current_task();
        kernel::<P>().ports.authority.acquire(task, raw_base, raw_end)
    }

    fn release(&self, raw_base: usize, raw_end: usize) -> Result<(), ErrorCode> {
        let task = kernel::<P>().execution_state.current_task();
        kernel::<P>().ports.authority.release(task, raw_base, raw_end)
    }

    fn read(&self, port: u16, width: PortWidth) -> u32 {
        kernel::<P>().ports.bus.read(port, width)
    }

    fn write(&self, port: u16, value: u32, width: PortWidth) {
        kernel::<P>().ports.bus.write(port, value, width);
    }

    fn read_words(&self, port: u16, destination: &mut [u16]) {
        kernel::<P>().ports.bus.read_words(port, destination);
    }

    fn write_words(&self, port: u16, source: &[u16]) {
        kernel::<P>().ports.bus.write_words(port, source);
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

pub(crate) struct KernelIpcHost<P: Platform> {
    marker: PhantomData<P>,
}

impl<P: Platform> KernelIpcHost<P> {
    pub(crate) fn new() -> Self {
        KernelIpcHost { marker: PhantomData }
    }
}

impl<P: Platform> IpcHost for KernelIpcHost<P> {
    fn connect(&self, service: &str) -> Result<IpcConnectionHandle, ErrorCode> {
        services().ipc_manager.borrow_mut().connect(service, kernel::<P>().execution_state.current_task()).map_err(ErrorCode::from)
    }

    fn disconnect(&self, connection: IpcConnectionHandle) {
        services().ipc_manager.borrow_mut().disconnect(connection);
    }

    fn bind(&self, service: &str) -> Result<IpcBindingHandle, ErrorCode> {
        services().ipc_manager.borrow_mut().bind_service(service).map_err(ErrorCode::from)
    }

    fn send_message(&self, envelope: &Message) -> Result<(), ErrorCode> {
        services().ipc_manager.borrow_mut().send_message(kernel::<P>().execution_state.current_task(), envelope).map_err(ErrorCode::from)
    }

    fn receive(&self, connection: IpcConnectionHandle) -> Option<FutureHandle> {
        services()
            .ipc_manager
            .borrow_mut()
            .receive_message_async(connection, current_group_owner::<P>(), kernel::<P>().execution_state.current_task())
    }

    fn accept(&self, binding: IpcBindingHandle) -> Option<FutureHandle> {
        services()
            .ipc_manager
            .borrow_mut()
            .accept_message_async(binding, current_group_owner::<P>(), kernel::<P>().execution_state.current_task())
    }

    fn write_data(&self, connection: IpcConnectionHandle, payload: &[u8]) -> Result<IpcDataHandle, ErrorCode> {
        services()
            .ipc_manager
            .borrow_mut()
            .write_data(kernel::<P>().execution_state.current_task(), connection, payload)
            .map_err(ErrorCode::from)
    }

    fn read_data(&self, token: IpcDataHandle, destination: &mut [u8]) -> Result<usize, ErrorCode> {
        services()
            .ipc_manager
            .borrow_mut()
            .read_data(kernel::<P>().execution_state.current_task(), token, destination)
            .map_err(ErrorCode::from)
    }

    fn release_data(&self, token: IpcDataHandle) -> Result<(), ErrorCode> {
        services()
            .ipc_manager
            .borrow_mut()
            .release_data(kernel::<P>().execution_state.current_task(), token)
            .map_err(ErrorCode::from)
    }
}

pub(crate) struct KernelProcessHost<P: Platform> {
    marker: PhantomData<P>,
}

impl<P: Platform> KernelProcessHost<P> {
    pub(crate) fn new() -> Self {
        KernelProcessHost { marker: PhantomData }
    }
}

impl<P: Platform> ProcessHost for KernelProcessHost<P> {
    fn print(&self, text: &str) {
        crate::platform::output::print(format_args!("{text}"));
    }

    fn now(&self) -> u64 {
        kernel::<P>().get_system_time()
    }

    fn sleep(&self, millis: u64) -> Result<(), ()> {
        kernel::<P>().sleep(millis, current_group_owner::<P>())
    }

    fn spawn(&self, entry: usize) -> Option<FutureHandle> {
        let caller = kernel::<P>().execution_state.current_task();
        let caller_group = services().task_manager.borrow().get_group(caller);
        caller_group.and_then(|group| {
            let task = kernel::<P>().task_factory.entrypoint::<P>(entry, group);
            kernel::<P>().schedule(task, FutureOwner::Group(group)).ok()
        })
    }

    fn task_yield(&self) {
        kernel::<P>().task_yield();
    }

    fn terminate(&self, status: i32) -> ! {
        kernel::<P>().terminate_with_status(status)
    }

    fn load_elf(&self, name: &str, elf: &[u8], arguments_blob: Vec<u8>) -> Result<FutureHandle, ElfError> {
        kernel::<P>()
            .load_elf_program(name, elf, arguments_blob, current_group_owner::<P>())
            .inspect_err(|error| crate::kprintln!("[ELF] '{name}' rejected: {error:?}"))
    }

    fn kill(&self, completion: FutureHandle) -> Result<(), KillError> {
        kernel::<P>().kill_task(completion)
    }
}
