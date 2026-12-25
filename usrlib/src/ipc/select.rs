use crate::error::CancelError;
use crate::handle::UserFutureHandle;
use crate::ipc::IpcError;
use crate::syscall::Syscall;
use alloc::vec::Vec;
use core::time::Duration;

pub mod sealed {
    use crate::handle::UserFutureHandle;
    use crate::ipc::IpcError;

    pub trait Sealed {
        fn parked_receive(&self) -> Result<UserFutureHandle, IpcError>;
    }
}

pub trait Waitable: sealed::Sealed {}

pub struct Selector {
    set: UserFutureHandle,
    timers: Vec<UserFutureHandle>,
}

impl Selector {
    pub fn new() -> Result<Self, IpcError> {
        let set = Syscall::waitset_create().map_err(|_| IpcError::Congested)?;
        Ok(Self {
            set,
            timers: Vec::new(),
        })
    }

    pub fn add_receive(&mut self, source: &impl Waitable, tag: u32) -> Result<(), IpcError> {
        let future = source.parked_receive()?;
        self.attach(future, tag)
    }

    pub fn add_future(&mut self, future: UserFutureHandle, tag: u32) -> Result<(), IpcError> {
        self.attach(future, tag)
    }

    pub fn add_timer(&mut self, after: Duration, tag: u32) -> Result<(), IpcError> {
        let timer =
            Syscall::timer_start(after.as_millis() as u64).ok_or(IpcError::Congested)?;
        self.timers.push(timer);
        self.attach(timer, tag)
    }

    pub fn wait(&mut self) -> Result<u32, IpcError> {
        let (_, tag) = Syscall::waitset_wait(self.set).map_err(|_| IpcError::Congested)?;
        Ok(tag)
    }

    fn attach(&mut self, future: UserFutureHandle, tag: u32) -> Result<(), IpcError> {
        Syscall::waitset_attach(self.set, future, tag).map_err(|_| IpcError::Congested)
    }
}

impl Drop for Selector {
    fn drop(&mut self) {
        for timer in core::mem::take(&mut self.timers) {
            if let Err(CancelError::AlreadyCompleted) = Syscall::future_cancel(timer) {
                Syscall::wait_future(timer);
            }
        }
        Syscall::waitset_drop(self.set);
    }
}
