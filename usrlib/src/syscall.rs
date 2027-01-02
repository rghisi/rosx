use crate::arch;
use crate::error::{
    CancelError, DataError, FutexError, IpcBindingError, IpcConnectionError, IpcReceiveError, IpcRegistryError,
    IpcSendError, IoError, IrqError, RomMapError, RomReleaseError, TaskExitError, TaskKillError,
    WaitsetError,
};
use crate::exit::ExitStatus;
use crate::handle::{UserBindingHandle, UserConnectionHandle, UserDataHandle, UserFutureHandle};
use crate::ipc::ReceivedMessage;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use system::error::{ErrorCode, is_token};
use system::io::IoGrant;
use system::ipc::{MESSAGE_PAYLOAD_BYTES, Message};
use system::rom::RomRef;
use system::syscall_numbers::SyscallNum;
use system::waitset::WaitEvent;

macro_rules! raw_ipc_syscall {
    ($name:ident $($rest:tt)*) => {
        #[cfg(feature = "raw")]
        pub fn $name $($rest)*

        #[cfg(not(feature = "raw"))]
        pub(crate) fn $name $($rest)*
    };
}

pub struct Syscall {}

/// Thread entry: the kernel enters here with the spawned function's
/// address; the thread leaves through the Exit syscall, never by
/// returning into the kernel. It does not detach stdio: those statics
/// belong to the whole process and the first thread out must not close
/// them for the rest. See docs/rationale/user-thread-entry.md.
pub extern "C" fn thread_start(function: usize) -> ! {
    let job: fn() = unsafe { core::mem::transmute(function) };
    job();
    arch::raw_syscall(SyscallNum::Exit as usize, 0, 0, 0, 0);
    loop {}
}

impl Syscall {
    pub fn spawn(entrypoint: usize) -> Option<UserFutureHandle> {
        let raw = arch::raw_syscall(
            SyscallNum::Spawn as usize,
            thread_start as *const () as usize,
            entrypoint,
            0,
            0,
        );
        UserFutureHandle::from_token(raw)
    }

    pub fn load_with_args(elf: &[u8], args: &[String]) -> Option<UserFutureHandle> {
        let blob = encode_arguments(args);
        let (blob_ptr, blob_len) = wire_pair(&blob);
        let raw = arch::raw_syscall(
            SyscallNum::LoadElf as usize,
            elf.as_ptr() as usize,
            elf.len(),
            blob_ptr,
            blob_len,
        );
        UserFutureHandle::from_token(raw)
    }

    pub fn task_yield() {
        arch::raw_syscall(SyscallNum::Yield as usize, 0, 0, 0, 0);
    }

    pub fn exit(code: u32) -> ! {
        crate::stdio::detach();
        arch::raw_syscall(SyscallNum::Exit as usize, code as usize, 0, 0, 0);
        loop {}
    }

    pub fn timer_start(ms: u64) -> Option<UserFutureHandle> {
        let raw = arch::raw_syscall(SyscallNum::TimerStart as usize, ms as usize, 0, 0, 0);
        UserFutureHandle::from_token(raw)
    }

    pub fn sleep(ms: u64) {
        match Syscall::timer_start(ms) {
            Some(handle) => Syscall::wait_future(handle),
            None => Syscall::task_yield(),
        }
    }

    pub fn now() -> u64 {
        arch::raw_syscall(SyscallNum::Now as usize, 0, 0, 0, 0) as u64
    }

    pub fn wait_future(handle: UserFutureHandle) {
        arch::raw_syscall(SyscallNum::WaitFuture as usize, handle.value(), 0, 0, 0);
    }

    pub fn wait_for_message(handle: UserFutureHandle) -> Result<ReceivedMessage, IpcReceiveError> {
        let mut envelope = Message::EMPTY;
        let raw = arch::raw_syscall(
            SyscallNum::WaitFuture as usize,
            handle.value(),
            &mut envelope as *mut Message as usize,
            0,
            0,
        );
        if is_token(raw) {
            Ok(ReceivedMessage::new(envelope))
        } else {
            Err(IpcReceiveError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn wait_for_exit_status(handle: UserFutureHandle) -> Result<ExitStatus, TaskExitError> {
        let mut status: i32 = 0;
        let raw = arch::raw_syscall(
            SyscallNum::WaitFuture as usize,
            handle.value(),
            &mut status as *mut i32 as usize,
            0,
            0,
        );
        if is_token(raw) {
            Ok(ExitStatus::from(status))
        } else {
            Err(TaskExitError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn is_future_completed(handle: UserFutureHandle) -> bool {
        let result =
            arch::raw_syscall(SyscallNum::IsFutureCompleted as usize, handle.value(), 0, 0, 0);
        result != 0
    }

    pub fn future_cancel(handle: UserFutureHandle) -> Result<(), CancelError> {
        let raw = arch::raw_syscall(SyscallNum::FutureCancel as usize, handle.value(), 0, 0, 0);
        if is_token(raw) {
            Ok(())
        } else {
            Err(CancelError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn futex_wait(address: *const u32, expected: u32) -> Result<UserFutureHandle, FutexError> {
        let raw = arch::raw_syscall(
            SyscallNum::FutexWait as usize,
            address as usize,
            expected as usize,
            0,
            0,
        );
        match UserFutureHandle::from_token(raw) {
            Some(handle) => Ok(handle),
            None => Err(FutexError::from(ErrorCode::from_code(raw))),
        }
    }

    pub fn futex_wait_blocking(address: *const u32, expected: u32) -> Result<(), FutexError> {
        let handle = Self::futex_wait(address, expected)?;
        let raw = arch::raw_syscall(
            SyscallNum::WaitFuture as usize,
            handle.value(),
            0,
            0,
            0,
        );
        if is_token(raw) {
            Ok(())
        } else {
            Err(FutexError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn futex_wake(address: *const u32, count: usize) -> Result<usize, FutexError> {
        let raw = arch::raw_syscall(
            SyscallNum::FutexWake as usize,
            address as usize,
            count,
            0,
            0,
        );
        if is_token(raw) {
            Ok(raw)
        } else {
            Err(FutexError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn kill(task_completion: UserFutureHandle) -> Result<(), TaskKillError> {
        let raw = arch::raw_syscall(SyscallNum::Kill as usize, task_completion.value(), 0, 0, 0);
        if is_token(raw) {
            Ok(())
        } else {
            Err(TaskKillError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn print(args: fmt::Arguments) {
        let s = alloc::fmt::format(args);
        arch::raw_syscall(SyscallNum::Print as usize, s.as_ptr() as usize, s.len(), 0, 0);
    }

    pub fn read_char() -> char {
        crate::input::read_char()
    }

    pub fn try_read_char() -> Option<char> {
        crate::input::try_read_char()
    }

    pub fn alloc(size: usize, align: usize) -> *mut u8 {
        arch::raw_syscall(SyscallNum::Alloc as usize, size, align, 0, 0) as *mut u8
    }

    pub fn dealloc(ptr: *mut u8, size: usize, align: usize) {
        arch::raw_syscall(SyscallNum::Dealloc as usize, ptr as usize, size, align, 0);
    }

    raw_ipc_syscall! { ipc_connect(service: &str) -> Result<UserConnectionHandle, IpcConnectionError> {
        let raw = arch::raw_syscall(
            SyscallNum::IpcConnect as usize,
            service.as_ptr() as usize,
            service.len(),
            0,
            0,
        );
        match UserConnectionHandle::from_token(raw) {
            Some(handle) => Ok(handle),
            None => Err(IpcConnectionError::from(ErrorCode::from_code(raw))),
        }
    } }

    raw_ipc_syscall! { ipc_disconnect(connection_handle: UserConnectionHandle) {
        arch::raw_syscall(
            SyscallNum::IpcDisconnect as usize,
            connection_handle.value(),
            0,
            0,
            0,
        );
    } }

    raw_ipc_syscall! { ipc_bind(service: &str) -> Result<UserBindingHandle, IpcBindingError> {
        let raw = arch::raw_syscall(
            SyscallNum::IpcBind as usize,
            service.as_ptr() as usize,
            service.len(),
            0,
            0,
        );
        match UserBindingHandle::from_token(raw) {
            Some(handle) => Ok(handle),
            None => Err(IpcBindingError::from(ErrorCode::from_code(raw))),
        }
    } }

    raw_ipc_syscall! { ipc_send(
        connection: UserConnectionHandle,
        data: &[u8; MESSAGE_PAYLOAD_BYTES],
    ) -> Result<(), IpcSendError> {
        let envelope = Message::new(connection.value() as u32, data);
        let raw = arch::raw_syscall(
            SyscallNum::IpcSendMessage as usize,
            &envelope as *const Message as usize,
            0,
            0,
            0,
        );
        if is_token(raw) {
            Ok(())
        } else {
            Err(IpcSendError::from(ErrorCode::from_code(raw)))
        }
    } }

    raw_ipc_syscall! { ipc_receive_message(
        connection_handle: UserConnectionHandle,
    ) -> Option<UserFutureHandle> {
        let raw = arch::raw_syscall(
            SyscallNum::IpcReceiveMessage as usize,
            connection_handle.value(),
            0,
            0,
            0,
        );
        UserFutureHandle::from_token(raw)
    } }

    raw_ipc_syscall! { ipc_accept_message(binding_handle: UserBindingHandle) -> Option<UserFutureHandle> {
        let raw = arch::raw_syscall(
            SyscallNum::IpcAcceptMessage as usize,
            binding_handle.value(),
            0,
            0,
            0,
        );
        UserFutureHandle::from_token(raw)
    } }

    raw_ipc_syscall! { ipc_data_write(
        connection: UserConnectionHandle,
        payload: &[u8],
    ) -> Result<UserDataHandle, DataError> {
        let raw = arch::raw_syscall(
            SyscallNum::IpcDataWrite as usize,
            connection.value(),
            payload.as_ptr() as usize,
            payload.len(),
            0,
        );
        match UserDataHandle::from_token(raw) {
            Some(handle) => Ok(handle),
            None => Err(DataError::from(ErrorCode::from_code(raw))),
        }
    } }

    raw_ipc_syscall! { ipc_data_read(token: usize, dst: &mut [u8]) -> Result<usize, DataError> {
        let raw = arch::raw_syscall(
            SyscallNum::IpcDataRead as usize,
            token,
            dst.as_mut_ptr() as usize,
            dst.len(),
            0,
        );
        if is_token(raw) {
            Ok(raw)
        } else {
            Err(DataError::from(ErrorCode::from_code(raw)))
        }
    } }

    raw_ipc_syscall! { ipc_list_classes(buffer: &mut [u8]) -> Result<usize, IpcRegistryError> {
        let raw = arch::raw_syscall(
            SyscallNum::IpcListClasses as usize,
            buffer.as_mut_ptr() as usize,
            buffer.len(),
            0,
            0,
        );
        if is_token(raw) {
            Ok(raw)
        } else {
            Err(IpcRegistryError::from(ErrorCode::from_code(raw)))
        }
    } }

    raw_ipc_syscall! { ipc_list_services(class: &str, buffer: &mut [u8]) -> Result<usize, IpcRegistryError> {
        let raw = arch::raw_syscall(
            SyscallNum::IpcListServices as usize,
            class.as_ptr() as usize,
            class.len(),
            buffer.as_mut_ptr() as usize,
            buffer.len(),
        );
        if is_token(raw) {
            Ok(raw)
        } else {
            Err(IpcRegistryError::from(ErrorCode::from_code(raw)))
        }
    } }

    pub fn rom_map(out: &mut RomRef) -> Result<(), RomMapError> {
        let raw = arch::raw_syscall(SyscallNum::RomMap as usize, out as *mut RomRef as usize, 0, 0, 0);
        if is_token(raw) {
            Ok(())
        } else {
            Err(RomMapError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn rom_release() -> Result<usize, RomReleaseError> {
        let raw = arch::raw_syscall(SyscallNum::RomRelease as usize, 0, 0, 0, 0);
        if is_token(raw) {
            Ok(raw)
        } else {
            Err(RomReleaseError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn waitset_create() -> Result<UserFutureHandle, WaitsetError> {
        let raw = arch::raw_syscall(SyscallNum::WaitsetCreate as usize, 0, 0, 0, 0);
        match UserFutureHandle::from_token(raw) {
            Some(handle) => Ok(handle),
            None => Err(WaitsetError::from(ErrorCode::from_code(raw))),
        }
    }

    pub fn waitset_attach(
        set: UserFutureHandle,
        child: UserFutureHandle,
        tag: u32,
    ) -> Result<(), WaitsetError> {
        let raw = arch::raw_syscall(
            SyscallNum::WaitsetAttach as usize,
            set.value(),
            child.value(),
            tag as usize,
            0,
        );
        if is_token(raw) {
            Ok(())
        } else {
            Err(WaitsetError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn waitset_detach(
        set: UserFutureHandle,
        child: UserFutureHandle,
    ) -> Result<(), WaitsetError> {
        let raw = arch::raw_syscall(
            SyscallNum::WaitsetDetach as usize,
            set.value(),
            child.value(),
            0,
            0,
        );
        if is_token(raw) {
            Ok(())
        } else {
            Err(WaitsetError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn waitset_wait(set: UserFutureHandle) -> Result<(UserFutureHandle, u32), WaitsetError> {
        let mut event = WaitEvent { child: 0, tag: 0 };
        let raw = arch::raw_syscall(
            SyscallNum::WaitsetWait as usize,
            set.value(),
            &mut event as *mut WaitEvent as usize,
            0,
            0,
        );
        if is_token(raw) {
            match UserFutureHandle::from_token(event.child as usize) {
                Some(child) => Ok((child, event.tag)),
                None => Err(WaitsetError::ChildInvalid),
            }
        } else {
            Err(WaitsetError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn waitset_drop(set: UserFutureHandle) {
        arch::raw_syscall(SyscallNum::WaitsetDrop as usize, set.value(), 0, 0, 0);
    }

    pub fn port_in(port: u16, width: usize) -> Result<u32, IoError> {
        let mut slot: u32 = 0;
        let raw = arch::raw_syscall(
            SyscallNum::PortIn as usize,
            port as usize,
            width,
            &mut slot as *mut u32 as usize,
            0,
        );
        if is_token(raw) {
            Ok(slot)
        } else {
            Err(IoError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn port_out(port: u16, value: usize, width: usize) -> Result<(), IoError> {
        let raw = arch::raw_syscall(SyscallNum::PortOut as usize, port as usize, value, width, 0);
        if is_token(raw) {
            Ok(())
        } else {
            Err(IoError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn io_acquire(base: usize, len: usize) -> Result<IoGrant, IoError> {
        let mut grant = IoGrant { base: 0, space: 0 };
        let raw = arch::raw_syscall(
            SyscallNum::IoAcquire as usize,
            base,
            len,
            &mut grant as *mut IoGrant as usize,
            0,
        );
        if is_token(raw) {
            Ok(grant)
        } else {
            Err(IoError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn io_release(base: usize, len: usize) -> Result<(), IoError> {
        let raw = arch::raw_syscall(SyscallNum::IoRelease as usize, base, len, 0, 0);
        if is_token(raw) {
            Ok(())
        } else {
            Err(IoError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn irq_subscribe(irq: u32) -> Result<(), IrqError> {
        let raw = arch::raw_syscall(SyscallNum::IrqSubscribe as usize, irq as usize, 0, 0, 0);
        if is_token(raw) {
            Ok(())
        } else {
            Err(IrqError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn irq_clear(irq: u32) -> Result<(), IrqError> {
        let raw = arch::raw_syscall(SyscallNum::IrqClear as usize, irq as usize, 0, 0, 0);
        if is_token(raw) {
            Ok(())
        } else {
            Err(IrqError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn port_in_words(port: u16, destination: &mut [u16]) -> Result<(), IoError> {
        let raw = arch::raw_syscall(
            SyscallNum::PortInBlock as usize,
            port as usize,
            destination.as_mut_ptr() as usize,
            destination.len(),
            0,
        );
        if is_token(raw) {
            Ok(())
        } else {
            Err(IoError::from(ErrorCode::from_code(raw)))
        }
    }

    pub fn port_out_words(port: u16, source: &[u16]) -> Result<(), IoError> {
        let raw = arch::raw_syscall(
            SyscallNum::PortOutBlock as usize,
            port as usize,
            source.as_ptr() as usize,
            source.len(),
            0,
        );
        if is_token(raw) {
            Ok(())
        } else {
            Err(IoError::from(ErrorCode::from_code(raw)))
        }
    }
}

fn encode_arguments(args: &[String]) -> Vec<u8> {
    let mut blob = Vec::new();
    for argument in args {
        blob.extend_from_slice(argument.as_bytes());
        blob.push(0);
    }
    blob
}

fn wire_pair(blob: &[u8]) -> (usize, usize) {
    if blob.is_empty() {
        (0, 0)
    } else {
        (blob.as_ptr() as usize, blob.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_arguments_encodes_to_empty_blob_and_zero_zero_wire_pair() {
        let blob = encode_arguments(&[]);
        assert!(blob.is_empty());
        assert_eq!(wire_pair(&blob), (0, 0));
    }

    #[test]
    fn non_empty_blob_pairs_a_live_pointer_with_its_full_length() {
        let blob = encode_arguments(&[String::from("a")]);
        let (blob_ptr, blob_len) = wire_pair(&blob);
        assert_ne!(blob_ptr, 0);
        assert_ne!(blob_len, 0);
        assert_eq!(blob_len, blob.len());
    }

    #[test]
    fn two_arguments_encode_with_one_terminator_each() {
        let args = [String::from("a"), String::from("b")];
        assert_eq!(encode_arguments(&args), *b"a\0b\0");
    }

    #[test]
    fn encoded_size_is_argument_bytes_plus_argument_count() {
        let args = [
            String::from("pi"),
            String::from("alpha"),
            String::from("beta"),
        ];
        let blob = encode_arguments(&args);
        assert_eq!(blob, *b"pi\0alpha\0beta\0");
        let expected: usize = args.iter().map(String::len).sum::<usize>() + args.len();
        assert_eq!(blob.len(), expected);
        assert_eq!(blob.len(), 2 + 5 + 4 + 3);
    }
}
